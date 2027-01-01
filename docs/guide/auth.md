# Sign-in and accounts

Preset auth fields, users without remember tokens, session cookies, phone accounts and two-factor authentication.

## Preset fields

The `auth.*` and `profile.*` builders match the spec fixtures, and their fields are the
application's (§8.6, `presetRules`): `auth::profile_edit_with([(field, value), ..], email)` and
`auth::register_with([(field, value), ..])` put the application's fields (`first_name`,
`last_name`, ...) in place of `name` and keep the preset's email and password inputs, endpoint,
page mode, `POST` and dictionary texts; label such fields, since the dictionaries only know the
spec's names. `auth::login().without_remember()` leaves the remember-me checkbox out (log in
with `remember(false)` then, whatever is posted), and `Form::field` / `Form::without_field` add
or remove fields on any preset. Field names must be unique, every email or password input of a
preset form (the application's too, such as `Field::email("backup_email")`) declares
`autocomplete` (`presetRules`), and a password input never carries a value (D20): a form that
breaks one of these fails to serialize and to read.

Since spec 0.3.0-alpha.1 two more rules are checked the same way (the spec's `check:schema`
checks them too since D68):

- **Unique input names (D28).** The input names of a form are every field's `name` plus
  `<name>_confirmation` for a `text` field with `confirmation: true`, and none repeats. So an
  application field `password_confirmation` next to the register preset's `password`, or a
  second `email` on `profile.edit`, fails.
- **Labels of application fields (D29).** On a preset form, every rendered field the
  dictionaries do not label carries a non-empty `label`. The dictionaries label a field named
  `code`, `email`, `name`, `password` or `remember` (`auth.field.<name>`,
  `auth::DICTIONARY_FIELD_NAMES`), a password input with `autocomplete: "new-password"`
  (`ui.password.new`), and the password input named `current_password` (`ui.password.current`;
  since D51 the single canonical name: `currentPassword` needs a `label`); a blank `label`
  counts as none; `auth::dictionary_labels` tells. A `current_password` password input sends
  `autocomplete: "current-password"` or none (D51); another token fails to serialize. A hidden input, a field with `visible: false` and a field that is not sent need no
  label. **Breaking:** an unlabelled application field such as `Field::text("first_name")` on
  `profile.edit`, which serialized before, now fails.

## Users without remember tokens

laravel-rust's `Auth::logout` always stores a new remember token, so a user provider that has
no `remember_token` column fails on logout. Register the guard with
`auth.session::<xitekit_laravel_rust::WithoutRememberTokens<Users>>()`: it skips that call for
users without a token (and only for them), so logout works; remember-me cannot, so use
`auth::login().without_remember()` ([`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md),
gap 14).

## Session cookies and sign-in (D135)

The auth cases check every sign-in answer's cookies, the session id change and the history
clearing (`access/two-factor-*`, `access/account-enumeration`, `access/phone-enumeration`).

- Serve the application over HTTPS with `APP_URL=https://...` (or `SESSION_SECURE_COOKIE=true`),
  so every cookie is `Secure`; never set `SESSION_SECURE_COOKIE=false`, which overrides an
  HTTPS `APP_URL`. Leave `SESSION_DOMAIN` unset (host-only), `SESSION_PATH` at `/`,
  `SESSION_HTTP_ONLY` on and `SESSION_SAME_SITE` at `lax` or `strict`. These settings apply to
  every cookie without its own attributes (the remember-me cookies included); the rule is
  `testing::cases::set_cookies_strict_problems`. Only `XSRF-TOKEN` may be readable by scripts.
- Sign in through `TwoFactor::sign_in` (or `auth.login(..)` then `signed_in`): the session id
  changes, so the cookies from before the sign-in are signed out, and the first page clears the
  history.
- A remember-me sign-in (the browser restarted) is cleared by `TwoFactor::guard`: mount it on
  every signed-in web route, after Inertia's middleware. The first request of a session that
  `sign_in` never bound marks the next page to clear the history and ends that session's
  locked-state tokens. Without the guard, clear the history yourself
  (`laravel::inertia::clear_history()`) on the first request of a session that the remember-me
  cookie signed in.
- A save answer that carries a created secret goes out exactly `no-store` through
  `save_answer`; never send a `SaveResponse` with a secret as a bare `Json`. After the
  `X-Xitekit` check (`400`), check the save ability before reading the body (a bare `403`, D160);
  refuse a client that is not JSON before the key is made (`save_answer` fails an Inertia
  visit, which would leave a key nobody saw); store only a hash; never send the secret again,
  on a load, a `422`, a later page or in a header. A plain SHA-256 is enough only for a key of
  128 or more random bits from the OS source (`laravel::str::random(40)` gives about 238);
  anything shorter or chosen by a person needs a password hash or a keyed HMAC, and lookups
  compare hashes in constant time.

## Phone accounts (D109)

An application may name accounts by phone. The forms come from `xitekit_core::auth`:
`login_phone(phone)` (number and password), `login_code(phone)` (sign-in by code, posting to
its own `LOGIN_CODE` endpoint), `register_phone_with(fields, phone)` (no password),
`forgot_phone(phone)`, the code pages `otp()` and `otp_sign_up()` (code plus the new password)
and `reset_code()` (code plus the new password), with `phone = auth::phone_input(["UA"])`.
The spec asks the application to put messages under `phone` on a number form and under `code`
on a code page, and to answer every code request with `auth.otp.sent` and every bad code with
`auth.otp.invalid`, for every number. A form that
mixes `email` and `phone`, asks a phone sign-up for a password, puts a `one-time-code` input on
a number form, or echoes a code fails to serialize.

The flows are `xitekit_laravel_rust::phone::PhoneAuth`: the application implements
`PhoneAccounts` (find by E.164, create in one step that fails on a taken number, reset the
password and revoke sessions and tokens, change the number) and an `OtpSender` (its SMS or
messenger provider; tests use `testing::FakeOtpSender`). The handlers call `request_code`,
`code_page`, `verify` (then `TwoFactor::sign_in_after_code`, so an enrolled actor still gets the D76
challenge), `reset_page`, `reset`, and for a number change, after checking `current_password`,
`request_change` and `confirm_change`. Codes, pending requests and counters live in the cache
(use `database` or `redis` in production); the session holds only ids. Never log the request
bodies of these endpoints. See `examples/demo/src/phone.rs`.

The per-number daily cap counts the codes of the last 24 hours (a rolling window, D111), and
codes are never all zeros. Conformance (D111): `run_auth_case` replays the spec's
`access/phone-enumeration` against a backend configured with `AuthFlow::otp_limits()` (the
case's per-number limits, per-session and per-client caps lifted), the sender fake as its
`OtpSender`, and `CaseBackend::sent_codes` returning `FakeOtpSender::codes()` (number and
purpose of each code, no notices) for `effects.sms`. The demo runs it with phone accounts in
place of the email forms (`DemoOptions::phone_only`).

## Password confirmation (D253)

Put `xitekit_laravel_rust::confirm::RequirePassword` (not laravel-rust's own `RequirePassword`)
in front of routes that issue secrets or raise privileges, behind the authentication
middleware. A plain-JSON call gets `423` with `X-Xitekit-Confirm: password` before the route
runs, and the renderer asks for the password in its own dialog and sends the call again once.
An Inertia visit or a document gets `303` to the confirmation page and comes back to the
visited URL (a `GET` outside `/_xk/`), for a write to the `back_to` page (with the D40
`return` of its body when that names the same path), else `home`; never `Referer`.

```rust,ignore
use std::time::Duration;
use xitekit_laravel_rust::confirm::{self, RequirePassword};

// `is_impersonating` is required: an impersonated session gets 403, never a prompt.
let guard = RequirePassword::within(Duration::from_secs(15 * 60), is_impersonating)
    .page("/confirm-password")         // renders xitekit_core::auth::confirm_password()
    .back_to("/api-keys")              // the page of the protected form
    .home("/admin");
route.post("/_xk/form/api-keys", store).middleware(guard);

// POST /_xk/auth/confirm-password, behind PageForm for the /confirm-password page
confirm::confirm_password(&request, &auth, &password, is_impersonating(&request), "/admin").await
```

Every password prompt of a sign-in shares one failed-password counter
(`confirm::PASSWORDS_PER_MINUTE`, 5 a minute; with the registry of sign-ins per actor and
sign-in, see "Active sign-ins"), reserved before the check: the endpoint and the
`current_password` of the two-factor settings already use it; take
`confirm::PasswordAttempts::of(&request, &user)?` and call `reserve()` before the check and
`passed()` after a right one where your application checks the current password, such
as `profile.password`, so a stolen session gets one guessing budget. A JSON client gets `204`;
an Inertia submit `303` back to where `RequirePassword` was. A wrong or empty password, and an
actor without one, is `422` with `This password is incorrect.` under `password`; over the limit
a JSON client gets `429` with `Retry-After` and an Inertia submit the throttle message under
`password`. The confirmation belongs to the actor and the login session (its rotating login
secret): `revoke_locked_states` (and so `signed_in` and `password_changed`) forgets it, and
another actor in the same session is never confirmed. Send
`SharedProps::password_confirmation()` on `app` pages of an actor who has a password, never in
an impersonated session, and only to renderers on a spec release with D253.

## Active sign-ins (D254)

`/_xk/profile/sessions` lists where the actor is signed in now, ends one of those sign-ins and
signs out everywhere else. laravel-rust keeps no such list in Redis, so
`xitekit_laravel_rust::sign_ins::SignIns` keeps one beside the sessions: a random handle in the
session, one encrypted entry under it in the store. Every request of a signed-in session looks
its entry up before the handler runs; no entry means that the sign-in was ended.

```rust,ignore
use xitekit_laravel_rust::sign_ins::{RedisSignIns, RememberMe, SignIns};

// One instance for the application, in the container (feature `sign-ins-redis`).
fn sign_ins() -> SignIns<User> {
    SignIns::new(
        RedisSignIns,                       // on the sessions' own connection
        RememberMe::rotated_by(rotate),     // or `never()`: no form offers remember-me
        |session| session.get("impersonator_id"), // `|_| None` when nobody impersonates
    )
    .idle(idle())                           // the same IdleTimeout as the middleware's
    .max_age(Duration::from_secs(8 * 24 * 60 * 60)) // only if the application has a limit
    .access_href("/profile/mcp")            // what these actions do not end
    .on_ended(audit)
}

// Store `token` as `UserProvider::update_remember_token` does; return the user read again.
async fn rotate(user: User, token: String) -> laravel::Result<User> { .. }

#[laravel::http::middleware]
async fn registry(auth: Auth<User>, sign_ins: Inject<SignIns<User>>, request: Request, next: Next)
    -> laravel::Result<Response>
{
    sign_ins.handle(&auth, request, next).await
}

web.append(inertia::middleware(HandleInertiaRequests));
web.append(registry);            // outside everything that ends a session
web.append(idle());
web.append(two_factor::guard);

// The page and its calls, behind `NoStore` and `Authenticate`; `second_factor` is the
// application's `TwoFactor`, or `NoSecondFactor`.
route.get("/profile/sessions", ..);              // render(Page::form(sign_ins.form(..)?)), None: 403
route.post("/_xk/profile/sessions/{*path}", ..); // sign_ins.action(&mut request, &auth, &second_factor, &path)
```

- Give the same registry to the two-factor flows with `TwoFactor::sign_ins(registry.clone())`:
  then turning two-factor on, and linking or unlinking a provider, take the other sign-ins off
  the list too. A new password does it by itself, whoever changed it.
- Both actions ask for the password, for a code when two-factor is on, or, when the actor has
  neither, for a sign-in of the last five minutes in this very browser. Wrong passwords are
  counted per actor **and sign-in** (5 a minute, 20 an hour), with a ceiling of 60 an hour per
  actor, so that a stolen session cannot use up its owner's tries. `confirm_password` and the
  two-factor settings share the counter. For a password prompt of your own take
  `confirm::PasswordAttempts::of(&request, &user)?` and call `reserve()` before the check and
  `passed()` after a right one.
- Remember-me: an ended browser with a valid cookie would be back at once. So ending one
  sign-in replaces the remember token of the user: the other devices keep their sessions and
  lose the cookie, and the browser that asked gets a new one (through `auth.login`, so the
  framework's login event fires). Devices remembered for the second factor are forgotten too.
- A sign-in past the idle window or `max_age` is left out of the list and ended with it, so
  applications that share the users and the store need the same two limits.
- While somebody impersonates, the session stays in the impersonator's list and ends with their
  sign-in. The id your function returns must serialize as the user's `auth_id` does (`1`, not
  `"1"`), else the session ends. A new password of the impersonator set by another application is
  noticed when the impersonation ends or when they open the list.
- "At once" means the next request. `on_ended` is the place to close open websocket
  connections, and for the audit; it gets the browser and address of each ended sign-in, never
  an id.
- Access tokens, connected agents and API keys are not sign-ins and stay; `access_href` links to
  their page.
- The address is `request.ip()`: set the trusted proxies. Private addresses are left out, since
  behind an untrusted proxy it is the proxy's (`private_addresses()` keeps them).
- Sessions need a store on the server: `redis` (with `maxmemory-policy noeviction`, as the
  sessions themselves do). With the `cookie` driver a signed-in request fails. For sessions in a
  database implement `SignInStore` over a table. `MemorySignIns` is for tests and one process.
- Nobody is signed out by the release that adds the registry: a session from before it is taken
  in at its next request, and "everywhere else" ends one that has not come back yet. The
  exception is a session that is impersonating at that moment: it ends.
- Going back to a version without the registry, a browser that was ended alone and has not come
  back since is signed in again until its session expires.

## Remembered browsers (D255)

"Remember me" of the framework is one token per user: no list shows it, and it cannot be ended
for one browser. `SignIns::remembered` offers the tick as a **remembered browser** instead: a
token per browser, in the registry, that signs the browser in again after its session ended. It
is off without this call.

```rust,ignore
SignIns::new(RedisSignIns, RememberMe::never(), impersonator) // `never()` is required with it
    .idle(idle())
    .remembered(
        // Nobody for a user who is gone, blocked or may not sign in: the one check before they
        // are signed in.
        Remembered::new(Duration::from_secs(30 * 24 * 60 * 60), |id| async move { active_user(id).await })
            // Pages that an emailed link or a provider leads to.
            .except(["/reset-password/", "/invitations/", "/auth/callback/"])
            .home("/dashboard")
            .sign_out_path("/logout")
            .on_reused(tell_the_user),
    )

// Before the session and the CSRF check: signing out forgets the browser also when its session
// is over. Call it after the rest of the group is set up.
#[laravel::http::middleware]
async fn sign_out(sign_ins: Inject<SignIns<User>>, request: Request, next: Next)
    -> laravel::Result<Response>
{
    sign_ins.forget_on_sign_out(request, next).await
}
web.prepend(sign_out);
```

- **The tick.** `TwoFactor::sign_in(.., remember, ..)` does the rest when it has the registry
  (`TwoFactor::sign_ins`): the token is made after the second factor, never before. A sign-in of
  your own calls `auth.login(&user)` and then `sign_ins.remember(&request, ticked)`, without
  `.remember(true)`: the framework's remember-me is not accepted any more, and `forget_on_sign_out` takes its cookie out of every answer. A `TwoFactor` without the registry makes no token.
- **The return.** Only a page visit returns: not a write, a plain-JSON call, a poll
  (`IdleTimeout::passive_paths`), a partial reload or a prefetch, and not while a second factor or
  a code is pending. The session is new and empty but for the wanted page and `locale`
  (`keep_in_session` for more). On the login page it goes on to the wanted page; name other pages
  for guests with `guest_pages`.
- **A copy shows.** Every return replaces the secret in the cookie, and a browser has one live
  sign-in. Requests that arrive together share it for 60 seconds. A return that failed before its
  answer went out (the store was silent) leaves the browser the secret and the sign-in it had, also
  after the minute. Any other older secret forgets the browser, ends its sign-in and calls `on_reused`. An answer that never arrived looks the
  same, so word the message as "we signed you out to be safe", not as a theft.
- **What ends it.** The time given to `Remembered::new` (at most 90 days) from the sign-in, which no return moves and activity does not stretch: an application that wants a sign-in every week gives a week. A sign-out, the
  next sign-in in that browser, a new password (this browser stays), a change of two-factor, a
  linked or unlinked provider, and both actions of the list. Call `sign_ins.end_every_sign_in(&user)`
  when you block an account or reset its two-factor.
- **What does not.** The idle end and the session's own lifetime: the next page signs the browser
  in again. `Remembered::idle_forgets` makes the idle end final, also for a browser whose session is already gone. A middleware of your own that limits the age of a session calls
  `sign_ins::only_session_over(&mut response)` on its answer when the browser may come back; without
  it the browser is forgotten. `SignIns::max_age` counts from the return.
- **No proof.** After a return a fresh sign-in, a password or a code is asked for as before, and
  wrong passwords go on counting. It never skips the second factor of a sign-in.
- **The countdown.** Share `sign_ins.session_settings(&request)?` instead of
  `IdleTimeout::session_settings`: a remembered browser gets no warning of an end that does not
  come.
- The cookie (`__Host-xk_browser_…`) needs HTTPS: with an `http://` `APP_URL` that is not this
  computer every request fails. `user_type` names the cookie too, so two kinds of account on one
  host keep apart.
- A new `APP_KEY` forgets the remembered browsers of actors with two-factor state in their session and, while servers with the old and the new key run side by side, may read a return as a reuse. Nobody else is signed out by it.
- `rememberedUntil` in the list goes only to renderers on a spec release with D255.

## Confirmation of a new browser (D256)

For actors **without** two-factor: a sign-in from a browser the actor has not confirmed asks for a one-time code sent to
their verified address. An actor with two-factor gets the challenge below and never this step. It is off unless you build
a `NewBrowser`. Two-factor is the better protection: who owns the mailbox can reset the password and read the code.

```rust,ignore
// Needs the registry of active sign-ins: it keeps the trusted browsers and knows the remembered ones.
let step = NewBrowser::new(MyAccounts, sign_ins.clone(), "/login", "/login/browser");
let flows = TwoFactor::new(store, "/login", "/two-factor-challenge", "/profile/two-factor")
    .sign_ins(sign_ins.clone())
    .new_browser(step.clone());

// Outermost `NoStore`, then `RedirectIfAuthenticated`.
route.get("/login/browser", ..);              // step.page(&request): the form, or the way to the login page
route.post(auth::NEW_BROWSER, ..)             // flows.confirm_browser(&mut request, &auth)
    .middleware(PageForm::new("/login/browser"));
route.post("/_xk/auth/browser/resend", ..);   // step.resend(&request)
```

Without `TwoFactor` call `step.sign_in(..)` after the password (`step.sign_in_after_code(..)` after a phone code) and
`step.submit(..)` on the endpoint.

- **Yours** (`NewBrowserAccounts`): the user by id (`None` when blocked), whether two-factor is on, the verified address,
  sending the mail, the audit. The mail names the browser (`mail.client`) and the time, says that somebody passed the
  first step and that whoever did not ask should change the password. No link, no code in the subject.
- **Before you turn it on** send yourself a test mail. A failing mail lets nobody in from a new browser; known browsers
  go on working. `NewBrowserEvent::MailFailed` tells you.
- **Every path counts.** Each sign-in after a password or a provider goes through `TwoFactor::sign_in`, and so must
  everything else that a password alone opens, such as an endpoint that issues an API token. A provider sign-in that opens
  the step is `SocialEvent::NewBrowserOpened`. After a phone code call
  `TwoFactor::sign_in_after_code`: that code is a one-time code already.
- **Known browsers** are not asked: one with a live remembered browser (D255), and one the actor confirmed with
  "Trust this device" ticked (30 days, `trust_for`, or `without_trust`). That trust never skips a two-factor
  challenge, is per actor, and ends with a new password, a change of two-factor or of a provider, a block
  (`end_every_sign_in`) and its entry in the list of sign-ins.
- **Limits.** A code has 8 digits, works once and for 10 minutes; an attempt lasts 15 minutes and 5 tries; ten wrong
  codes in 15 minutes lock the actor's codes, longer each time. One mail a minute, ten an hour, three resends per
  attempt. The page looks the same whatever happened to the mail.
- **No verified address**: the actor signs in as before and you are told (`NotAsked`). With `refuse_unverified` they see
  the page, get no mail, and need the operator's pass.
- **The way back in.** Call `step.reset_completed(&user)` after a password reset that the actor finished through their own
  mailbox or phone (for `PhoneAuth` in your `PhoneAccounts::reset_password`): it lifts the lock and the limits. For an actor who gets no mail at all make a console command that
  prints `step.issue_pass(&user).await?.code()` once: 15 minutes, one sign-in, typed into the same field, together with
  the password. Never put it behind a route or an MCP tool.
- The attempts, codes and counters are in the cache: a store every server shares, as for the two-factor challenge.
- The preset `auth.browser` goes only to renderers on a spec release with D256.

## Two-factor authentication (D76)

The library holds the flows; the application keeps the data and the policy. It implements
`two_factor::TwoFactorStore<User>` (secret encrypted at rest, recovery codes and device tokens
stored only as hashes, one conditional update for the accepted TOTP step and one conditional
delete per recovery code, whether an actor must use two-factor, how long a device is
remembered) and registers one `TwoFactor` in the container:

```rust
use xitekit_laravel_rust::two_factor::TwoFactor;

let flows = TwoFactor::new(MyTwoFactorStore::new(), "/login", "/two-factor-challenge", "/profile/two-factor")
    .allow(["/logout", xitekit_core::auth::LOGOUT]);
```

laravel-rust 0.6 and later have two-factor and personal access tokens of their own. Keep them
off next to these flows: on a `#[derive(Authenticatable)]` user, don't name a field
`two_factor` (the derive reads it as the framework's credentials; rename it and keep the column
with `#[column("two_factor")]`) or a method `token_can`, and don't call
`PendingLogin::with_two_factor`.

`TwoFactor::limits(TwoFactorLimits { .. })` tightens the challenge lifetime (default 15
minutes), the tries per challenge (5) and the per-actor throttle (10 per 15 minutes); a limit
looser than D76 allows panics. `NewEnrollment::existing(&user, secret, &codes, last_step)`
stores an enrollment that exists elsewhere (another system's accounts, the spec's case actors)
through `TwoFactorStore::enable`.

- Login: after `Auth::validate`, call `flows.sign_in(request, &auth, &user, remember, "/dashboard")`
  instead of `signed_in`. Without two-factor it signs in; with it, it keeps a challenge in the
  cache (opaque id in the session, 15 minutes, 5 tries) and redirects to the challenge page.
  `remember` is applied only after the second step. Don't use `Auth::attempt` here: it signs
  in itself and skips these flows.
- Login throttle: since laravel-rust 0.6, `Auth::validate` itself allows five attempts a
  minute per login and client network, so don't count the same attempts again with
  `rate_limit::attempt`. Its refusal reaches an Inertia visit as D26's 303 with the message
  under the login field, but a JSON client gets a 429 without `Retry-After`. Keep a counter of
  your own only for that, or for a stricter limit. A looser limit (a declared
  `auth.loginThrottle` above five a minute, D178) cannot go through `validate`: it needs a
  password check of its own that pads and rehashes as `validate` does
  ([`docs/laravel-rust-gaps.md`](../laravel-rust-gaps.md), gap 25).
- Challenge: `GET /two-factor-challenge` renders `flows.challenge_page(&request)` (`auth::two_factor()`,
  never the account's email); `POST auth::TWO_FACTOR` calls `flows.challenge(&mut request, &auth)`
  behind `PageForm`. One message (`CODE_INVALID`) for every wrong code; both or neither field
  is `422` under `code`; 10 failures per actor per 15 minutes (challenge, confirm and code
  re-authentication together) lock the actor (`429`); the login step answers the same while
  locked. TOTP is SHA-1, 6 digits, 30 s, window ±1, and a step is never accepted twice.
- Settings: `GET /profile/two-factor` renders `flows.settings_form(&user)`; `POST
  /_xk/profile/two-factor/{action}` calls `flows.action(&mut request, &auth, action)` for
  `enable`, `confirm`, `recovery-codes` and `disable`. Plain JSON only (`400` for Inertia or
  without `X-Xitekit`), `403` for an action the state does not offer, `409` for an expired or
  foreign setup, `422` for a wrong password or code, and `Cache-Control: no-store` on every
  answer. The secret, the `otpauth://` URI and the recovery codes are sent once, in these
  answers only, never in a page.
- Caching (D76 item 8): put `NoStore` outermost on the challenge page, the challenge endpoint,
  the settings page and the settings actions (outside `Authenticate` and
  `RedirectIfAuthenticated`), so their answers (pages, redirects, refusals, throttled answers)
  carry exactly `Cache-Control: no-store`; the guard marks its own sign-out and confinement
  answers. The `access/two-factor-*` cases pin it. Answers of other `web`-group or global
  middleware (an asset-version `409`) are not covered.
- Guard: append `flows.guard(&auth, request, next)` as a web middleware. It binds each
  session to the actor's two-factor credentials: a session that signed in without the second
  step (a forgotten login path, a password reset, an invitation, `acting_as`), or that dates
  from before the current enrollment (another session confirmed or reset it), is signed out;
  only that session ends, the actor's other devices and remember-me stay. A remember-me
  sign-in passes with its companion cookie, bound to the enrollment and the remember token
  (a logout, which rotates the token, kills it). Rotating `APP_KEY` signs enrolled actors out
  of their sessions once (fail closed). An actor the store
  `required` confines is limited to the settings page, its endpoint and the `allow` list
  until enrolled, and cannot disable.
- Remember device: only when the store returns `remember_device_for`, only after a TOTP code
  (never a recovery code), a 256-bit token stored as a SHA-256 hash; regenerating codes,
  enabling or disabling forget the devices. It skips the challenge, never the password. The
  application must also call `TwoFactor::revoke_devices` when the password changes or is
  reset, on "log out other sessions" and on an administrator's reset (D76 item 5, D138):
  `PasswordChanged` (lifts the lockout) only for a change that asked for the current password
  in a session that passed the second factor, `PasswordReplaced` for any other new password. The cookie is `__Host-xk_2fa_device`
  (`TwoFactor::device_cookie` names another; keep the `__Host-` prefix): persistent for the
  store's lifetime, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`. Leave `SESSION_DOMAIN`
  unset (D135): the framework would add it as `Domain`, and browsers drop a `__Host-` cookie
  that carries one. Revocation and expiry are
  checked on the server: a copy of the cookie kept past either never skips the challenge
  (D138, `access/two-factor-remember-device`).
- Throttle: 5 wrong codes discard a challenge or a setup; 10 per actor per 15 minutes lock
  every second-factor check of the actor (challenge, `confirm`, `code` re-authentication)
  until the window passes. On top of that every 10th failed code of the actor locks the
  checks, for 15 minutes the first time, then 30 minutes, 1, 2 and at most 4 hours, from the
  failure that caused it. Failures count toward that until 24 hours pass without one, so
  spreading guesses over windows does not dodge it. An accepted code (a sign-in, a confirm, a
  `code` re-authentication) clears the failures since the last one (D191), but not a lock in
  force or the lockouts already served, so the next lockout still lengthens; a guesser who
  knows the password gets at most 9 silent guesses between the holder's sign-ins, so tell
  the holder about failed codes since their last sign-in. While locked, checks answer `429` with
  `Retry-After` (the message under `email` on an Inertia visit) and are not evaluated or
  counted (a refused challenge submit still uses one of the challenge's 5 tries); the login
  step answers the same either way. Call `flows.reset_lockout(&user)` after a password change
  that asked for the current password in a session that passed the second factor, after a
  reset through the actor's mailbox, and on an administrator's reset of the actor's
  two-factor. `TwoFactorEvent::LockedOut` fires once per lockout.
- `TwoFactorStore::on_event` runs after the state changed; a failing hook is logged and never
  fails the flow.
- Primitives for an application that needs them: `TotpSecret`, `Totp` (RFC 6238, also
  SHA-256/512 and 8 digits), `RecoveryCodes::generate` / `candidates` (HMAC under the
  application key, bound to the actor, every key of `APP_PREVIOUS_KEYS` tried).
- Conformance (D91, D106, D107): `testing::cases::run_auth_case(&backend, dir)` replays the
  spec's `access/two-factor-*` cases and `access/account-enumeration` (login, reset-link,
  reset and sign-up answer a known and an unknown email alike, and a sign-up never signs in:
  each `sameAs` twin is compared with its known twin, the unknown email replaced by the known
  one, the head of pair visits and the `Set-Cookie` names, set or cleared, included (D174); the actor's row in `effects.db` is read through `CaseBackend::table_rows`, which such a
  backend implements). The application implements `testing::cases::CaseBackend`: an
  application on the case's `input.json` `auth` (pages, endpoints, `AuthFlow::limits()`,
  `SESSION_EXPIRE_ON_CLOSE=true`), `provision` (password hash, reset token,
  `NewEnrollment::existing`, the policy flag) and `sign_in` for cases that start signed in.
  The runner moves the application clock to each step's `at`, drops session cookies on
  `restart`, sends the D24/D48 headers, and checks status, `Location`, headers, bodies after
  `ignore`, `has` and the leak values (every credential, secret, recovery code and submitted
  code), and the empty-or-`{message}` rule of steps without a body; `validate` (the spec's
  schemas) is required. Two leniencies, both laravel-rust's answers: with
  `CaseBackend::origin`, a same-origin absolute `Location` (`http://localhost/login`) counts as
  its path, and a `validation-error` body's top-level `message` is not compared when the case
  has none. The demo passes all seven (`examples/demo/src/tests_cases.rs`).
- SEC-1 resource cases (D101 and later): `testing::cases::run_resource_case(&backend, dir)`
  replays a case that is not about sign-in (`access/options-scope` first) once per actor in a
  fresh application, with the same checks and leak values (the case's `leaks` per actor;
  the `ignored` list of any `meta` is not scanned, it echoes the client's input; a value of 7
  or more digits also leaks through any 7 consecutive of its digits in one JSON string). In a
  table case a `GET` of `table.url` without headers is the plain-JSON data call, and when the
  case has `expected.<actor>.schema.json`, each actor's Inertia visit of that page (before the
  steps, leak-scanned) must carry it as `props.schema` (table defaults written out); an
  Inertia page body is compared without Inertia's own page-object keys the case leaves out
  (`encryptHistory`, `sharedProps`, ...). The demo's `tests_access/table.rs` passes
  `access/scoping`, `access/masked-sort-blocked`, `access/relation-counts`,
  `access/column-hidden`, `access/table-query-rules`, `access/filter-invalid-422` and
  `access/action-per-row-policy`. The page step of a dashboard or
  detail case is compared on `props.schema`; `tests_access/dashboard.rs` passes
  `access/dashboard-widgets` and `tests_access/detail.rs` `access/detail-activity`. The
  application implements `testing::cases::ResourceCaseBackend`: `application` (a fresh
  database holding `seed.sql`, the case's form, table or page built on its own xitekit
  builders and served inside `input.json` `scope`), `sign_in` (a session that answers as the
  actor, with its `abilities` and `attributes`) and `validate`. `ResourceCase` gives the
  typed `form` (`CaseForm`, `CaseField` with D101's `source`), `resource` and `scope`. An
  options body's `cursor: null` counts as absent. The demo's adapter
  (`examples/demo/src/tests_access.rs`) builds the `async_select` fields as `ModelOptions` over
  the case resource and answers through `field_options` / `options_answer`, and serves live
  validation (`access/validate-scope`, D102) through `validate_request` with a `Scope` over the
  same rows, and resolve (`access/resolve-scope`, D103) through `resolve_request`; deliberately
  broken adapters (no scope, no `see` gate, no mask, the ability before the scope, resolving an
  unwritable change, no visibility) must fail the cases. The inbox case
  (`access/notifications-scope`, D104) also checks `effects.db` through
  `ResourceCaseBackend::table_rows`; the adapter answers with `notifications_answer` (`no-store`).
  The palette case (`access/palette-scope`, D105) searches through `palette_request` and
  answers with `PaletteSearch::answer` (`no-store`): per module the `see` gate, the scope and
  only columns the actor sees unmasked, matched with `col(..).contains` (never a raw `LIKE`).
- Case DSL steps (D126), both runners: `vars` and `{{name}}` placeholders in the URL, header
  values, body strings and multipart fields, filled in one pass per actor with the value the
  actor captured earlier (`capture` on an expected step: a body pointer to a string or safe
  integer, or exactly one `header:<Name>`; a missing value fails the step), else the fallback.
  In a URL the value is percent-encoded (`encodeURIComponent`); a URL that is one placeholder is
  inserted raw and must be a page link outside `/_xk/`; a body string that is one placeholder
  keeps the captured JSON type. Captured values of 4 or more characters are leak values of the
  actor's later answers (shorter ones, such as a small key, would match any answer).
  `multipart` sends text fields and the synthetic files of `docs/fixtures.md` (`text`, `png`,
  `svg-script`, `html`, padded or cut to `size`) with their declared name and type; an
  `OPTIONS` step sends exactly its headers, no body and no cookie. In a resource case
  `restart` drops every cookie and, unless the case is a guest one, calls
  `ResourceCaseBackend::sign_in` again (a new login session; the old one stays alive); in an
  `auth` case it keeps the persistent cookies (D76). `401`, `405`, `413` and `415` are
  expected statuses like any other; their answers carry an empty body or exactly `{message}`,
  as `400`, `403` and `404` do. A literal `{{` that is not a well-formed placeholder of a
  declared var breaks the case.

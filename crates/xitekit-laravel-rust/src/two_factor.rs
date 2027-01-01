//! Two-factor authentication on laravel-rust (D76): the sign-in challenge, the
//! `profile.twofactor` actions, the per-actor throttle, remember-device and the session guard.
//!
//! The boundary is the spec's (D76 item 1). This module ships the flows and the primitives:
//! TOTP ([`Totp`], [`TotpSecret`]), recovery codes ([`RecoveryCodes`]), remember-device tokens,
//! the challenge and setup state, the throttles and the guard. The application implements
//! [`TwoFactorStore`]: it stores the secret encrypted, the code hashes, the last accepted step
//! and the device-token hashes, and it decides the policy (who must use two-factor, the issuer,
//! whether and how long a device is remembered), audit and notifications
//! ([`TwoFactorStore::on_event`]).
//!
//! # Wiring
//!
//! ```text
//! login handler       check the password (Auth::validate), then two_factor.sign_in(..)
//! GET  /two-factor    two_factor.challenge_page(&request)     -> the auth.twofactor form
//! POST /_xk/auth/two-factor   two_factor.challenge(..)        (guest routes, behind PageForm)
//! GET  /profile/two-factor    two_factor.settings_form(&user) -> the profile.twofactor form
//! POST /_xk/profile/two-factor/{action}   two_factor.action(..)   (signed-in, plain JSON)
//! every signed-in route       two_factor.guard(..) in a #[middleware] of the application
//! ```
//!
//! # No bypass
//!
//! Every path that signs an actor in goes through [`TwoFactor::sign_in`] (after a one-time code to
//! a phone [`TwoFactor::sign_in_after_code`]; or it ends at the login page): password login, sign-in through an external provider (`crate::social`, D215),
//! password reset, invitation acceptance, registration, email verification. A remember-me cookie is issued only after the challenge passed. The guard
//! signs out a session of an enrolled actor that was not opened by `sign_in` under the current
//! enrollment (a bare `auth.login`, a session from before `confirm`, a remember-me cookie from
//! before enrollment), so a forgotten path fails closed.
//!
//! # State
//!
//! Challenges, pending setups and attempt counters live in the application's cache under
//! opaque ids, never in the session cookie: use the `database` or `redis` cache store in
//! production (the `memory` store is per process). The session keeps only the ids and the
//! enrollment version it was signed in under.

use std::marker::PhantomData;

use hmac::{Hmac, KeyInit, Mac};
use laravel::auth::{Auth, Authenticatable};
use laravel::cache;
use laravel::cookie::{Cookie, SameSite};
use laravel::hash::Password;
use laravel::http::{IntoResponse, Json, Next, Redirect, Request, Response, StatusCode};
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use xitekit_core::auth::{
    self, TwoFactorAction, TwoFactorResponse, TwoFactorSetup, TwoFactorState,
};
use xitekit_core::{Form, LocalHref};

use crate::Client;

/// How long a challenge or a pending setup lives (D76: at most 15 minutes).
pub const CHALLENGE_SECONDS: i64 = 15 * 60;
/// Failed codes a challenge or a pending setup allows; the last one discards it (D76).
pub const CHALLENGE_ATTEMPTS: i64 = 5;
/// Failed second-factor codes per actor per [`ACTOR_WINDOW_SECONDS`], across challenges,
/// `confirm` and `code` re-authentication (D76, MUST).
pub const ACTOR_ATTEMPTS: i64 = 10;
/// The window of [`ACTOR_ATTEMPTS`].
pub const ACTOR_WINDOW_SECONDS: i64 = 15 * 60;
/// The longest lock of an actor's second-factor checks after repeated lockouts (D76 SHOULD).
/// Every [`ACTOR_ATTEMPTS`]th failed code of an actor since its last accepted code locks for
/// [`ACTOR_WINDOW_SECONDS`], each
/// further lockout twice as long as the one before, up to this cap.
pub const LOCKOUT_MAX_SECONDS: i64 = 4 * 60 * 60;
/// How long an actor's failed codes and served lockouts count toward the escalation after the
/// last failure; then it starts over, so no lock is permanent. An accepted code clears the
/// failures toward the next lockout but not the lockouts already served (D191).
pub const LOCKOUT_MEMORY_SECONDS: i64 = 24 * 60 * 60;
/// The flow limits of [`TwoFactor`]: by default the loosest D76 allows ([`CHALLENGE_SECONDS`],
/// [`CHALLENGE_ATTEMPTS`], [`ACTOR_ATTEMPTS`] per [`ACTOR_WINDOW_SECONDS`]). An application may
/// tighten them ([`TwoFactor::limits`]); the D91 cases set them from `input.json` `auth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TwoFactorLimits {
    /// How long a challenge or a pending setup lives, at most [`CHALLENGE_SECONDS`].
    pub lifetime_seconds: i64,
    /// Failed codes a challenge or a pending setup allows, at most [`CHALLENGE_ATTEMPTS`].
    pub max_attempts: i64,
    /// Failed codes per actor per window that lock its checks, at most [`ACTOR_ATTEMPTS`].
    pub max_failures: i64,
    /// The window of `max_failures` and the first lock, at least [`ACTOR_WINDOW_SECONDS`].
    pub window_seconds: i64,
}

impl Default for TwoFactorLimits {
    fn default() -> Self {
        Self {
            lifetime_seconds: CHALLENGE_SECONDS,
            max_attempts: CHALLENGE_ATTEMPTS,
            max_failures: ACTOR_ATTEMPTS,
            window_seconds: ACTOR_WINDOW_SECONDS,
        }
    }
}

impl TwoFactorLimits {
    /// Whether every limit is at least as strict as D76 allows (and none is zero).
    #[must_use]
    pub fn within_d76(&self) -> bool {
        (1..=CHALLENGE_SECONDS).contains(&self.lifetime_seconds)
            && (1..=CHALLENGE_ATTEMPTS).contains(&self.max_attempts)
            && (1..=ACTOR_ATTEMPTS).contains(&self.max_failures)
            && (ACTOR_WINDOW_SECONDS..=LOCKOUT_MAX_SECONDS).contains(&self.window_seconds)
    }
}

/// Recovery codes in a fresh set (D76: 8 to 16, 10 recommended).
pub const RECOVERY_CODES: usize = 10;
/// Wrong current passwords per actor per minute on the settings actions (D50); the settings
/// count on the shared counter of [`crate::confirm::PASSWORDS_PER_MINUTE`] (D253 item 5).
#[deprecated(note = "the settings count on `confirm::PASSWORDS_PER_MINUTE` (D253 item 5)")]
pub const REAUTH_PER_MINUTE: u32 = 5;

/// The one message of every wrong, reused or malformed code (D76 item 2).
pub const CODE_INVALID: &str = "The code is invalid.";
/// The message of a submit with both or neither of `code` and `recovery_code`.
pub const CODE_REQUIRED: &str = "Enter one code.";
/// The message under `email` on the login page after a challenge expired or was discarded.
pub const CHALLENGE_EXPIRED: &str = "Your sign-in has expired. Please sign in again.";
/// The message of a wrong current password on a settings action.
pub const PASSWORD_INVALID: &str = "The password is incorrect.";

const SESSION_CHALLENGE: &str = "_xk_2fa.challenge";
const SESSION_DEAD_CHALLENGE: &str = "_xk_2fa.expired";
const SESSION_SETUP: &str = "_xk_2fa.setup";
pub(crate) const SESSION_VERSION: &str = "_xk_2fa.version";
pub(crate) const SESSION_GENERATION: &str = "_xk_2fa.generation";
/// How long an actor's session generation ([`TwoFactor::end_other_sessions`]) is kept: as long
/// as a remember-me cookie lives.
const GENERATION_SECONDS: i64 = 400 * 24 * 60 * 60;
const DEVICE_COOKIE: &str = "__Host-xk_2fa_device";
pub(crate) const REMEMBER_COOKIE: &str = "xk_2fa_remember";
/// The session guard's remember-me cookie (laravel-rust's `web` guard).
pub(crate) const REMEMBER_WEB_COOKIE: &str = "remember_web";

// ---------------------------------------------------------------------------------------------
// Primitives
// ---------------------------------------------------------------------------------------------

/// A TOTP secret (D76 item 6): at least 160 bits from a CSPRNG. `Debug` is redacted; store it
/// encrypted ([`to_base32`](Self::to_base32) into an `Encrypted<String>` column) and read it
/// back with [`from_base32`](Self::from_base32).
#[derive(Clone, PartialEq, Eq)]
pub struct TotpSecret(Vec<u8>);

impl std::fmt::Debug for TotpSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TotpSecret([redacted])")
    }
}

impl TotpSecret {
    /// A fresh 20-byte (160-bit) secret.
    ///
    /// # Errors
    ///
    /// When the system has no random bytes.
    pub fn generate() -> laravel::Result<Self> {
        let mut bytes = vec![0u8; 20];
        getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
        Ok(Self(bytes))
    }

    /// The secret as RFC 4648 base32 without padding, uppercase (the `setup.secret` of D76).
    /// It is the secret itself: encrypt it at rest, never log it.
    #[must_use]
    pub fn to_base32(&self) -> String {
        base32_encode(&self.0)
    }

    /// A secret stored with [`to_base32`](Self::to_base32); `None` when it is not whole base32
    /// of at least 160 bits.
    #[must_use]
    pub fn from_base32(text: &str) -> Option<Self> {
        base32_decode(text)
            .filter(|bytes| bytes.len() >= 20)
            .map(Self)
    }

    /// Any whole, non-empty base32 secret, whatever its length: a runner reads a server's
    /// secret as it is (D155).
    #[cfg(feature = "testing")]
    pub(crate) fn from_base32_any(text: &str) -> Option<Self> {
        base32_decode(text)
            .filter(|bytes| !bytes.is_empty())
            .map(Self)
    }

    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The HMAC of a TOTP (RFC 6238). Authenticator apps support `Sha1` best, the D76 default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TotpAlgorithm {
    /// HMAC-SHA1.
    Sha1,
    /// HMAC-SHA256.
    Sha256,
    /// HMAC-SHA512.
    Sha512,
}

/// TOTP parameters (RFC 6238): SHA1, 6 digits and a 30-second step by default (D76 item 6),
/// accepting the steps `t-1`, `t` and `t+1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totp {
    algorithm: TotpAlgorithm,
    digits: u32,
}

impl Default for Totp {
    fn default() -> Self {
        Self {
            algorithm: TotpAlgorithm::Sha1,
            digits: 6,
        }
    }
}

/// The TOTP step length in seconds.
pub const TOTP_PERIOD: i64 = 30;

impl Totp {
    /// The D76 default: SHA1, 6 digits, 30 seconds.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Another HMAC (stated in the URI as `algorithm`).
    #[must_use]
    pub fn algorithm(mut self, algorithm: TotpAlgorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// 8 digits instead of 6.
    #[must_use]
    pub fn eight_digits(mut self) -> Self {
        self.digits = 8;
        self
    }

    /// The step of a Unix time in seconds.
    #[must_use]
    pub fn step_at(unix_seconds: i64) -> u64 {
        u64::try_from(unix_seconds.div_euclid(TOTP_PERIOD)).unwrap_or(0)
    }

    /// The code of `step` (RFC 4226 dynamic truncation), zero-padded.
    #[must_use]
    pub fn code(&self, secret: &TotpSecret, step: u64) -> String {
        let message = step.to_be_bytes();
        let digest: Vec<u8> = match self.algorithm {
            TotpAlgorithm::Sha1 => hmac_bytes::<Hmac<Sha1>>(secret.bytes(), &message),
            TotpAlgorithm::Sha256 => hmac_bytes::<Hmac<Sha256>>(secret.bytes(), &message),
            TotpAlgorithm::Sha512 => hmac_bytes::<Hmac<Sha512>>(secret.bytes(), &message),
        };
        let offset = usize::from(digest[digest.len() - 1] & 0x0f);
        let binary = (u32::from(digest[offset] & 0x7f) << 24)
            | (u32::from(digest[offset + 1]) << 16)
            | (u32::from(digest[offset + 2]) << 8)
            | u32::from(digest[offset + 3]);
        let modulus = 10u32.pow(self.digits);
        format!("{:0width$}", binary % modulus, width = self.digits as usize)
    }

    /// The step `input` matches at `unix_seconds` (`t-1`, `t` or `t+1`), or `None`. Spaces
    /// are removed first; anything but the right number of digits never matches. Every
    /// candidate is compared in constant time. The caller records the step and refuses a step
    /// at or before the last accepted one (no replay).
    #[must_use]
    pub fn verify(&self, secret: &TotpSecret, input: &str, unix_seconds: i64) -> Option<u64> {
        let input: String = input.chars().filter(|c| !c.is_whitespace()).collect();
        if input.len() != self.digits as usize || !input.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let now = Self::step_at(unix_seconds);
        let mut found = None;
        for step in [now.saturating_sub(1), now, now.saturating_add(1)] {
            if constant_time_eq(self.code(secret, step).as_bytes(), input.as_bytes())
                && found.is_none()
            {
                found = Some(step);
            }
        }
        found
    }

    /// The `otpauth://totp/` key URI of D76 for `secret`, `issuer` and `account` (encoded per
    /// component). The renderer draws the QR code from it locally.
    #[must_use]
    pub fn otpauth_uri(&self, secret: &TotpSecret, issuer: &str, account: &str) -> String {
        let issuer_enc = encode_uri_component(issuer);
        let algorithm = match self.algorithm {
            TotpAlgorithm::Sha1 => "SHA1",
            TotpAlgorithm::Sha256 => "SHA256",
            TotpAlgorithm::Sha512 => "SHA512",
        };
        format!(
            "otpauth://totp/{issuer_enc}:{}?secret={}&issuer={issuer_enc}&algorithm={algorithm}&digits={}&period={TOTP_PERIOD}",
            encode_uri_component(account),
            secret.to_base32(),
            self.digits,
        )
    }
}

fn hmac_bytes<M: Mac + KeyInit>(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = <M as KeyInit>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(BASE32[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(BASE32[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

fn base32_decode(text: &str) -> Option<Vec<u8>> {
    if ![0, 2, 4, 5, 7].contains(&(text.len() % 8)) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let value = BASE32.iter().position(|b| *b == c)?;
        buffer = (buffer << 5) | u32::try_from(value).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    // Leftover bits of a canonical encoding are zero.
    if buffer & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The stored form of one recovery code: HMAC-SHA-256 under the application key, bound to the
/// actor (D76 item 4). Keep these, never the codes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecoveryHash(String);

impl RecoveryHash {
    /// A hash read back from storage.
    pub fn new(hash: impl Into<String>) -> Self {
        Self(hash.into())
    }

    /// The hash as stored (lowercase hex).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A fresh set of recovery codes and their hashes. Show `codes` once (in the
/// `recoveryCodes` answer) and store only `hashes`.
pub struct RecoveryCodes {
    /// The codes, `xxxxx-xxxxx` (50 bits each).
    pub codes: Vec<String>,
    /// Their hashes under the current application key, in the same order.
    pub hashes: Vec<RecoveryHash>,
}

impl std::fmt::Debug for RecoveryCodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RecoveryCodes([{} redacted])", self.codes.len())
    }
}

/// 32 letters and digits without `l`, `o`, `0` and `1`: 5 bits a character, unbiased from a
/// byte.
const RECOVERY_ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// `length` characters of [`RECOVERY_ALPHABET`] from the system's CSPRNG: 5 bits each.
pub(crate) fn random_characters(length: usize) -> laravel::Result<String> {
    let mut bytes = vec![0u8; length];
    getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
    Ok(bytes
        .iter()
        .map(|byte| char::from(RECOVERY_ALPHABET[usize::from(byte & 31)]))
        .collect())
}

impl RecoveryCodes {
    /// [`RECOVERY_CODES`] codes for `actor` (see [`actor_key`]).
    ///
    /// # Errors
    ///
    /// When the system has no random bytes or the application key is missing.
    pub fn generate(actor: &str) -> laravel::Result<Self> {
        let mut codes: Vec<String> = Vec::with_capacity(RECOVERY_CODES);
        while codes.len() < RECOVERY_CODES {
            let chars = random_characters(10)?;
            let code = format!("{}-{}", &chars[..5], &chars[5..]);
            if !codes.contains(&code)
                && xitekit_core::auth::recovery_codes_problem(&[
                    code.clone(),
                    "a1b2c-d3e4f".into(),
                    "a2b3c-d4e5f".into(),
                    "a3b4c-d5e6f".into(),
                    "a4b5c-d6e7f".into(),
                    "a5b6c-d7e8f".into(),
                    "a6b7c-d8e9f".into(),
                    "a7b8c-d9e2f".into(),
                ])
                .is_none()
            {
                codes.push(code);
            }
        }
        let key = app_key()?;
        let hashes = codes
            .iter()
            .map(|code| recovery_hash(&key, actor, code))
            .collect();
        Ok(Self { codes, hashes })
    }

    /// The hashes `input` may have under the current and every previous application key
    /// (`APP_PREVIOUS_KEYS`), for [`TwoFactorStore::consume_recovery_code`]. Case, spaces and
    /// hyphens are ignored.
    ///
    /// # Errors
    ///
    /// When the application key is missing.
    pub fn candidates(actor: &str, input: &str) -> laravel::Result<Vec<RecoveryHash>> {
        let encrypter = encrypter()?;
        Ok(encrypter
            .keys()
            .map(|key| recovery_hash(key, actor, input))
            .collect())
    }
}

fn recovery_hash(key: &[u8], actor: &str, code: &str) -> RecoveryHash {
    let normalized = auth::normalize_recovery_code(code);
    RecoveryHash(keyed_hex(
        key,
        &[
            b"xitekit.2fa.recovery",
            actor.as_bytes(),
            normalized.as_bytes(),
        ],
    ))
}

/// The stored form of a remember-device token: its SHA-256 (the token has 256 random bits).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceTokenHash(String);

impl DeviceTokenHash {
    /// A hash read back from storage.
    pub fn new(hash: impl Into<String>) -> Self {
        Self(hash.into())
    }

    /// The hash as stored (lowercase hex).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The hash of `token`, the value the device cookie carries.
    #[must_use]
    pub fn of(token: &str) -> Self {
        Self(hex(&Sha256::digest(token.as_bytes())))
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn keyed_hex(key: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any key length");
    for part in parts {
        mac.update(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        mac.update(part);
    }
    hex(&mac.finalize().into_bytes())
}

fn encrypter() -> laravel::Result<laravel::crypt::Encrypter> {
    laravel::crypt::Encrypter::from_config(&laravel::config().app)
        .map_err(|error| laravel::Error::msg(format!("two-factor needs APP_KEY: {error}")))
}

pub(crate) fn app_key() -> laravel::Result<Vec<u8>> {
    Ok(encrypter()?.key().to_vec())
}

pub(crate) fn random_token() -> laravel::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| laravel::Error::msg("no random bytes"))?;
    Ok(hex(&bytes))
}

/// The key of an actor in counters, hashes and cache entries: the JSON of its id.
///
/// # Errors
///
/// When the id does not serialize.
pub fn actor_key<U: Authenticatable>(user: &U) -> laravel::Result<String> {
    Ok(serde_json::to_string(&user.auth_id())?)
}

pub(crate) fn now_seconds() -> i64 {
    laravel::now().timestamp().as_second()
}

// ---------------------------------------------------------------------------------------------
// The application side
// ---------------------------------------------------------------------------------------------

/// A confirmed enrollment, as the application stores it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Enrollment {
    /// The TOTP secret (decrypted).
    pub secret: TotpSecret,
    /// Unused recovery codes.
    pub recovery_codes_left: u8,
}

impl Enrollment {
    /// An enrollment with its secret and the number of unused recovery codes.
    #[must_use]
    pub fn new(secret: TotpSecret, recovery_codes_left: u8) -> Self {
        Self {
            secret,
            recovery_codes_left,
        }
    }
}

/// What [`TwoFactorStore::enable`] stores, in one write.
#[derive(Debug)]
#[non_exhaustive]
pub struct NewEnrollment {
    /// The confirmed secret: store it encrypted.
    pub secret: TotpSecret,
    /// The step the confirming code was accepted for: the first "last accepted step".
    pub accepted_step: u64,
    /// The recovery-code hashes of the first set.
    pub recovery_codes: Vec<RecoveryHash>,
}

impl NewEnrollment {
    /// An enrollment that exists elsewhere, for [`TwoFactorStore::enable`]: moving accounts
    /// from another system, or the actors of the spec's sign-in cases (D91,
    /// [`crate::testing::cases`]). `secret` is base32, `recovery_codes` are in clear (stored as
    /// their hashes for `user`), `last_step` the last accepted TOTP step (0 for none).
    ///
    /// # Errors
    ///
    /// A secret that is not base32 of at least 160 bits, recovery codes D76 refuses (8 to 16,
    /// unique, 10 or more characters of letters and digits), or a missing application key.
    pub fn existing<U: Authenticatable>(
        user: &U,
        secret: &str,
        recovery_codes: &[String],
        last_step: u64,
    ) -> laravel::Result<Self> {
        let secret = TotpSecret::from_base32(secret)
            .filter(|secret| secret.bytes().len() >= 20)
            .ok_or_else(|| {
                laravel::Error::msg("two-factor secret: not base32 of 160 bits or more")
            })?;
        if let Some(problem) = auth::recovery_codes_problem(recovery_codes) {
            return Err(laravel::Error::msg(format!("recovery codes: {problem}")));
        }
        let key = app_key()?;
        let actor = actor_key(user)?;
        Ok(Self {
            secret,
            accepted_step: last_step,
            recovery_codes: recovery_codes
                .iter()
                .map(|code| recovery_hash(&key, &actor, code))
                .collect(),
        })
    }
}

/// Something the application may audit or notify the actor about (D76: enabled, disabled,
/// recovery code used, codes regenerated, lockout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TwoFactorEvent {
    /// `confirm` turned two-factor on.
    Enabled,
    /// `disable` turned it off.
    Disabled,
    /// A new set of recovery codes replaced the old one.
    RecoveryCodesRegenerated,
    /// A recovery code was used (on the challenge or to re-authenticate).
    RecoveryCodeUsed,
    /// The per-actor throttle locked the actor's second-factor checks: once per lockout, each
    /// one longer than the one before (up to [`LOCKOUT_MAX_SECONDS`]).
    LockedOut,
    /// A device was remembered after the challenge.
    DeviceRemembered,
}

/// Why an actor's remembered devices are revoked ([`TwoFactor::revoke_devices`], D138).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeviceRevocation {
    /// A password change that proved the actor (it asked for the current password in a session
    /// that passed the second factor): devices forgotten and the lockout lifted. Use it only
    /// then: lifting the lockout hands whoever holds the session a fresh set of guesses.
    PasswordChanged,
    /// Any other new password (a reset by mail or phone code, one an administrator set):
    /// devices forgotten, the lockout kept.
    PasswordReplaced,
    /// "Log out other sessions": devices forgotten, the lockout kept.
    OtherSessionsEnded,
    /// An administrator reset the actor's two-factor: it is turned off, devices forgotten and
    /// the lockout lifted; the actor enrolls again.
    AdminReset,
}

/// Storage and policy of two-factor authentication: the application's side (D76 item 1).
///
/// Methods with a body have the safe default. Every method that changes state must be atomic
/// on its own: `accept_step` is one conditional update (`… SET last_step = ? WHERE id = ? AND
/// (last_step IS NULL OR last_step < ?)`, answering whether a row changed), and
/// `consume_recovery_code` is one conditional delete answering whether a row was deleted, so
/// two concurrent submits of one code never both succeed.
pub trait TwoFactorStore<U: Authenticatable>: Send + Sync + 'static {
    /// The user with `id`, or `None` when it is gone or may not sign in (suspended): the
    /// challenge re-checks the actor with it.
    fn user(&self, id: &U::Id) -> impl Future<Output = laravel::Result<Option<U>>> + Send;

    /// The actor's confirmed enrollment, or `None`.
    fn enrollment(
        &self,
        user: &U,
    ) -> impl Future<Output = laravel::Result<Option<Enrollment>>> + Send;

    /// Turn two-factor on: store the secret (encrypted), the accepted step and the recovery
    /// hashes, replacing anything stored before.
    fn enable(
        &self,
        user: &U,
        enrollment: NewEnrollment,
    ) -> impl Future<Output = laravel::Result<()>> + Send;

    /// Turn two-factor off: delete the secret, the last step and the recovery hashes.
    fn disable(&self, user: &U) -> impl Future<Output = laravel::Result<()>> + Send;

    /// Record `step` as the last accepted TOTP step when it is after the stored one, in one
    /// atomic update; `false` when it is not (a replayed code).
    fn accept_step(
        &self,
        user: &U,
        step: u64,
    ) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Delete the one recovery hash among `candidates` (the code under the current and previous
    /// application keys) in one atomic delete; `true` when one was deleted.
    fn consume_recovery_code(
        &self,
        user: &U,
        candidates: &[RecoveryHash],
    ) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Replace every recovery hash of the actor with `hashes`.
    fn replace_recovery_codes(
        &self,
        user: &U,
        hashes: Vec<RecoveryHash>,
    ) -> impl Future<Output = laravel::Result<()>> + Send;

    /// The issuer in the `otpauth://` URI (the application's name).
    fn issuer(&self) -> String;

    /// The account in the `otpauth://` URI (an email or a login name).
    fn account_name(&self, user: &U) -> String;

    /// Whether the policy requires `user` to use two-factor (a role, a tenant setting). The
    /// guard confines a session that must enroll; `disable` is not offered. Default: no one.
    fn required(&self, user: &U) -> impl Future<Output = laravel::Result<bool>> + Send {
        let _ = user;
        async { Ok(false) }
    }

    /// How long a remembered device skips the challenge, or `None` (the default) when the
    /// application does not offer remember-device. 30 days at most is recommended.
    fn remember_device_for(&self) -> Option<std::time::Duration> {
        None
    }

    /// Store a remembered device's token hash until `expires_at` (Unix seconds). Only called
    /// when [`remember_device_for`](Self::remember_device_for) is set.
    fn remember_device(
        &self,
        user: &U,
        token: &DeviceTokenHash,
        expires_at: i64,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (user, token, expires_at);
        async {
            Err(laravel::Error::msg(
                "remember_device_for is set, but the store does not keep device tokens",
            ))
        }
    }

    /// Whether `token` is a remembered, unexpired device of `user`.
    fn device_remembered(
        &self,
        user: &U,
        token: &DeviceTokenHash,
    ) -> impl Future<Output = laravel::Result<bool>> + Send {
        let _ = (user, token);
        async { Ok(false) }
    }

    /// Revoke every remembered device of `user` (on enable, disable, regenerate; call it too
    /// when the password changes or is reset, on "log out other sessions" and on an
    /// administrator's reset; on a password change or reset and an administrator's reset
    /// also call [`TwoFactor::reset_lockout`]).
    fn forget_devices(&self, user: &U) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = user;
        async { Ok(()) }
    }

    /// The actor's session generation ([`TwoFactor::end_other_sessions`], D215 item 6): an
    /// opaque value the guard requires of every session of the actor. Keep it durably (a
    /// column of the user row): the default keeps it in the cache, where a flush or an
    /// eviction forgets it, and the guard then signs out every session that held one (fail
    /// closed) but accepts again a remember-me cookie issued before the first generation.
    fn session_generation(
        &self,
        user: &U,
    ) -> impl Future<Output = laravel::Result<Option<String>>> + Send {
        async move { cache::get::<String>(&generation_key(&actor_key(user)?)).await }
    }

    /// Store the actor's session generation (see [`session_generation`](Self::session_generation)).
    fn set_session_generation(
        &self,
        user: &U,
        generation: &str,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        async move {
            cache::put(
                &generation_key(&actor_key(user)?),
                generation,
                GENERATION_SECONDS.seconds(),
            )
            .await
        }
    }

    /// Audit and notify (D76: the application's channel). Default: nothing.
    fn on_event(
        &self,
        user: &U,
        event: TwoFactorEvent,
    ) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (user, event);
        async { Ok(()) }
    }
}

// ---------------------------------------------------------------------------------------------
// Flows
// ---------------------------------------------------------------------------------------------

/// The two-factor flows of one user type over the application's [`TwoFactorStore`]. Build one
/// and keep it (a container instance or a `static`); every method is `&self`.
pub struct TwoFactor<U, S> {
    store: S,
    totp: Totp,
    login_page: LocalHref,
    challenge_page: LocalHref,
    settings_page: LocalHref,
    settings_endpoint: String,
    allowed: Vec<String>,
    limits: TwoFactorLimits,
    device_cookie: String,
    sign_ins: Option<crate::sign_ins::SignIns<U>>,
    new_browser: Option<crate::new_browser::NewBrowser<U>>,
    user: PhantomData<fn() -> U>,
}

impl<U, S> std::fmt::Debug for TwoFactor<U, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwoFactor")
            .field("login_page", &self.login_page)
            .field("challenge_page", &self.challenge_page)
            .field("settings_page", &self.settings_page)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct Challenge {
    user: Value,
    remember: bool,
    version: String,
    target: String,
}

#[derive(Serialize, Deserialize)]
struct PendingSetup {
    user: Value,
    secret: String,
    /// The actor's sign-in mark when the setup was issued: a later sign-in of the actor, in
    /// any session, ends the setup (D155).
    #[serde(default)]
    signed_in: Option<String>,
}

/// A second-factor code that was accepted.
enum Accepted {
    Totp,
    Recovery,
}

impl<U, S> TwoFactor<U, S>
where
    U: Authenticatable,
    S: TwoFactorStore<U>,
{
    /// The flows over `store`, with the pages: where the challenge is (`/two-factor`), where
    /// the settings are (`/profile/two-factor`) and the login page (`/login`).
    ///
    /// # Panics
    ///
    /// When a page is not a same-origin `localHref`: it is configuration.
    #[track_caller]
    pub fn new(store: S, login_page: &str, challenge_page: &str, settings_page: &str) -> Self {
        let page = |page: &str| {
            LocalHref::parse(page).unwrap_or_else(|error| panic!("TwoFactor::new: {error}"))
        };
        Self {
            store,
            totp: Totp::default(),
            login_page: page(login_page),
            challenge_page: page(challenge_page),
            settings_page: page(settings_page),
            settings_endpoint: auth::PROFILE_TWO_FACTOR.to_owned(),
            allowed: Vec::new(),
            limits: TwoFactorLimits::default(),
            device_cookie: DEVICE_COOKIE.to_owned(),
            sign_ins: None,
            new_browser: None,
            user: PhantomData,
        }
    }

    /// Another settings endpoint than [`auth::PROFILE_TWO_FACTOR`] (under `/_xk/profile/`).
    #[must_use]
    pub fn settings_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.settings_endpoint = endpoint.into();
        self
    }

    /// Paths a session that must enroll may still use, besides the settings page and endpoint:
    /// sign-out and the locale switch (each path and everything under it).
    #[must_use]
    pub fn allow<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<String>,
    {
        self.allowed.extend(paths.into_iter().map(Into::into));
        self
    }

    /// Stricter flow limits than the defaults (D76 item 9, D91 item 4).
    ///
    /// # Panics
    ///
    /// When a limit is looser than D76 allows ([`TwoFactorLimits::within_d76`]): it is
    /// configuration.
    #[must_use]
    #[track_caller]
    pub fn limits(mut self, limits: TwoFactorLimits) -> Self {
        assert!(
            limits.within_d76(),
            "TwoFactor::limits: {limits:?} is looser than D76 allows"
        );
        self.limits = limits;
        self
    }

    /// Another name for the remember-device cookie than `__Host-xk_2fa_device`. Keep a `__Host-`
    /// name (`__Host-xk_device`): the browser then keeps it host-only, `Secure` and on `/`
    /// (D138).
    ///
    /// # Panics
    ///
    /// When `name` is not a cookie name (`[A-Za-z0-9_-]`, an optional `__Host-` or `__Secure-`
    /// prefix), is a bare prefix, or is one of the framework's own cookies (`XSRF-TOKEN`,
    /// `laravel_session`, `remember_web`): it is configuration.
    #[must_use]
    #[track_caller]
    pub fn device_cookie(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        let bare = name
            .strip_prefix("__Host-")
            .or_else(|| name.strip_prefix("__Secure-"))
            .unwrap_or(&name);
        assert!(
            !bare.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                && ![
                    "XSRF-TOKEN",
                    "laravel_session",
                    REMEMBER_WEB_COOKIE,
                    REMEMBER_COOKIE
                ]
                .contains(&bare),
            "TwoFactor::device_cookie: `{name}` is not a cookie name of its own"
        );
        self.device_cookie = name;
        self
    }

    /// The application's registry of active sign-ins (D254): where these flows end the actor's
    /// other sessions (two-factor turned on, a provider linked or unlinked,
    /// [`end_other_sessions`](Self::end_other_sessions)), the registry ends them too, so none
    /// stays in the list.
    ///
    /// # Panics
    ///
    /// When [`new_browser`](Self::new_browser) is built over another registry: it is
    /// configuration.
    #[must_use]
    #[track_caller]
    pub fn sign_ins(mut self, sign_ins: crate::sign_ins::SignIns<U>) -> Self {
        assert!(
            self.sign_ins
                .as_ref()
                .filter(|_| self.new_browser.is_some())
                .is_none_or(|known| known.is_same(&sign_ins)),
            "TwoFactor: new_browser and sign_ins take the same registry"
        );
        self.sign_ins = Some(sign_ins);
        self
    }

    /// Ask an actor without two-factor for a mailed code when they sign in from a browser they
    /// have not confirmed (D256). Off without this call. The registry the step was built over is
    /// the one of these flows too ([`sign_ins`](Self::sign_ins)): a change of two-factor or of a
    /// provider ends the trusted browsers there.
    ///
    /// # Panics
    ///
    /// When [`sign_ins`](Self::sign_ins) got another registry: it is configuration.
    #[must_use]
    #[track_caller]
    pub fn new_browser(mut self, step: crate::new_browser::NewBrowser<U>) -> Self {
        let sign_ins = step.registry().clone();
        self.new_browser = Some(step);
        self.sign_ins(sign_ins)
    }

    /// The store.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Lift the per-actor throttle of `user`: the window, a running lock and the escalation.
    /// For an administrator's reset of the actor's two-factor and after a password change or
    /// reset (the lockout may have come from someone who knew the old password). Only after a
    /// change that proved the actor: a password change that asks for the current password in
    /// a session that passed the second factor, or a reset through the actor's own mailbox;
    /// otherwise it hands whoever holds the session a fresh set of guesses.
    ///
    /// # Errors
    ///
    /// Cache failures.
    pub async fn reset_lockout(&self, user: &U) -> laravel::Result<()> {
        lift_lock(&actor_key(user)?).await
    }

    /// Revoke every remembered device of `user` for `reason` (D76 item 5, D138), with what that
    /// reason also needs: [`reset_lockout`](Self::reset_lockout) after a proved password change
    /// or an administrator's reset, and turning two-factor off (with [`TwoFactorEvent::Disabled`])
    /// on an administrator's reset. Call it from those flows instead of
    /// [`TwoFactorStore::forget_devices`] alone; enabling, disabling and regenerating codes
    /// through [`action`](Self::action) already revoke them.
    ///
    /// # Errors
    ///
    /// Store and cache failures.
    pub async fn revoke_devices(&self, user: &U, reason: DeviceRevocation) -> laravel::Result<()> {
        if reason == DeviceRevocation::AdminReset {
            self.store.disable(user).await?;
        }
        self.store.forget_devices(user).await?;
        if matches!(
            reason,
            DeviceRevocation::PasswordChanged | DeviceRevocation::AdminReset
        ) {
            self.reset_lockout(user).await?;
        }
        if reason == DeviceRevocation::AdminReset {
            self.notify(user, TwoFactorEvent::Disabled).await;
        }
        Ok(())
    }

    /// The version of the actor's enrollment the session is signed in under: a keyed hash of
    /// the actor and its secret, `off` when it has none.
    fn version(&self, user: &U, enrollment: Option<&Enrollment>) -> laravel::Result<String> {
        let key = app_key()?;
        let actor = actor_key(user)?;
        let secret = enrollment.map_or(&b"off"[..], |enrollment| enrollment.secret.bytes());
        Ok(keyed_hex(
            &key,
            &[b"xitekit.2fa.version", actor.as_bytes(), secret],
        ))
    }

    /// The credentials version of a challenge (D76 item 2): changes when the password changes
    /// and when two-factor is enabled, disabled or reset, not when a code is used.
    fn credentials(&self, user: &U, enrollment: Option<&Enrollment>) -> laravel::Result<String> {
        let key = app_key()?;
        let password = user.auth_password().map_or("", |hash| hash.as_str());
        let version = self.version(user, enrollment)?;
        Ok(keyed_hex(
            &key,
            &[
                b"xitekit.2fa.credentials",
                password.as_bytes(),
                version.as_bytes(),
            ],
        ))
    }

    /// The value of the remember-me companion cookie: bound to the enrollment version and to
    /// the actor's remember token, so it dies with every remember cookie when the token
    /// rotates (a logout) and with every enrollment change. Without remember-token support
    /// it is bound to the enrollment version only.
    fn companion(
        &self,
        user: &U,
        version: &str,
        generation: Option<&str>,
    ) -> laravel::Result<String> {
        let token = user.remember_token().unwrap_or("").as_bytes();
        let key = app_key()?;
        Ok(match generation {
            None => keyed_hex(&key, &[b"xitekit.2fa.remember", version.as_bytes(), token]),
            Some(generation) => keyed_hex(
                &key,
                &[
                    b"xitekit.2fa.remember",
                    version.as_bytes(),
                    token,
                    generation.as_bytes(),
                ],
            ),
        })
    }

    /// The actor's session generation, once [`end_other_sessions`](Self::end_other_sessions)
    /// made one: its value and the keyed hash of the session that made it.
    async fn generation(&self, user: &U) -> laravel::Result<Option<(String, String)>> {
        Ok(self
            .store
            .session_generation(user)
            .await?
            .and_then(|stored| {
                stored
                    .split_once('.')
                    .map(|(value, kept)| (value.to_owned(), kept.to_owned()))
            }))
    }

    /// The step that a `Location` of a [`sign_in`](Self::sign_in) answer leads to, if any.
    pub(crate) fn step_of(&self, location: &str) -> Option<NextStep> {
        let path = location
            .split_once("://")
            .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
            .unwrap_or(location);
        let browser = self.new_browser.as_ref();
        if path == self.challenge_page.as_str() {
            Some(NextStep::Challenge)
        } else if browser.is_some_and(|step| step.is_page(path)) {
            Some(NextStep::NewBrowser)
        } else {
            None
        }
    }

    /// End every other session of `user` and keep this one (D215 item 6, as `confirm` does
    /// for two-factor): a new session generation for the actor, which the
    /// [`guard`](Self::guard) requires of every session and of every remember-me cookie, so
    /// other sessions and other devices' remember-me cookies are signed out at their next
    /// request; this session and its remember-me cookie take the new one. Remembered devices
    /// are revoked too ([`DeviceRevocation::OtherSessionsEnded`]). Apply the returned function
    /// to the answer of this request.
    ///
    /// Needs the [`guard`](Self::guard) on every signed-in route, and a shared cache store.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn end_other_sessions(
        &self,
        request: &Request,
        user: &U,
    ) -> laravel::Result<impl FnOnce(Response) -> Response + use<U, S>> {
        let finish = self.new_generation(request, user).await?;
        self.sign_ins_ended(request, user).await?;
        Ok(finish)
    }

    /// The other sessions of `user` are over: so are their entries in the registry.
    async fn sign_ins_ended(&self, request: &Request, user: &U) -> laravel::Result<()> {
        match &self.sign_ins {
            Some(sign_ins) => sign_ins.others_ended(request, user).await,
            None => Ok(()),
        }
    }

    /// [`end_other_sessions`](Self::end_other_sessions) without the registry of sign-ins.
    pub(crate) async fn new_generation(
        &self,
        request: &Request,
        user: &U,
    ) -> laravel::Result<impl FnOnce(Response) -> Response + use<U, S>> {
        let generation = random_token()?;
        let session = request.session()?;
        // The session that ends the others keeps its place even when a parallel request of it
        // still carries the old generation (D215 item 6).
        let kept = kept_session(&session.id())?;
        self.store
            .set_session_generation(user, &format!("{generation}.{kept}"))
            .await?;
        session.put(SESSION_GENERATION, &generation);
        self.revoke_devices(user, DeviceRevocation::OtherSessionsEnded)
            .await?;
        let enrollment = self.store.enrollment(user).await?;
        let version = self.version(user, enrollment.as_ref())?;
        let companion = request
            .cookie(REMEMBER_COOKIE)
            .map(|_| self.companion(user, &version, Some(&generation)))
            .transpose()?;
        Ok(move |response: Response| match companion {
            Some(companion) => {
                response.with_cookie(Cookie::new(REMEMBER_COOKIE, companion).forever())
            }
            None => response,
        })
    }

    /// One other session of `user` is over ([`SignIns`](crate::sign_ins::SignIns)), and `fresh` is
    /// the user with a new remember token: remembered devices are revoked, and this browser's
    /// remember-me companion, if it was right, follows the token.
    pub(crate) async fn one_ended(
        &self,
        request: &Request,
        user: &U,
        fresh: &U,
    ) -> laravel::Result<impl FnOnce(Response) -> Response + use<U, S>> {
        self.revoke_devices(user, DeviceRevocation::OtherSessionsEnded)
            .await?;
        let enrollment = self.store.enrollment(user).await?;
        let version = self.version(user, enrollment.as_ref())?;
        let stored = self.generation(user).await?;
        let generation = stored.as_ref().map(|(value, _)| value.as_str());
        let held = self.companion(user, &version, generation)?;
        let companion = request
            .cookie(REMEMBER_COOKIE)
            .filter(|cookie| constant_time_eq(cookie.as_bytes(), held.as_bytes()))
            .map(|_| self.companion(fresh, &version, generation))
            .transpose()?;
        Ok(move |response: Response| match companion {
            Some(companion) => {
                response.with_cookie(Cookie::new(REMEMBER_COOKIE, companion).forever())
            }
            None => response,
        })
    }

    /// Tell the store about `event` after the state changed. A failing hook (an audit or a
    /// notification) never undoes or fails the flow: it is logged.
    async fn notify(&self, user: &U, event: TwoFactorEvent) {
        if let Err(error) = self.store.on_event(user, event).await {
            tracing::warn!(?event, %error, "a two-factor event hook failed");
        }
    }

    /// Sign `user` in after the password was checked: the second step of every login.
    ///
    /// Without two-factor, or with a remembered device, it signs in as
    /// [`signed_in`](crate::signed_in) does: a new session id, `remember` applied, a fresh
    /// history and a full load to the page the guest wanted (or `fallback`). With two-factor it
    /// does not sign in: it regenerates the session id, keeps a pending challenge for 15
    /// minutes in the cache and redirects to the challenge page. The answer is the same whether
    /// or not the actor is locked by the throttle (D76: the lock never confirms a password).
    ///
    /// With [`new_browser`](Self::new_browser) an actor without two-factor goes to the page of
    /// that step first, unless the browser is known (D256). Call this after a password or a
    /// provider; after a one-time code to the actor's phone call
    /// [`sign_in_after_code`](Self::sign_in_after_code).
    ///
    /// # Errors
    ///
    /// Store, cache and session failures; a server error without `APP_KEY`.
    pub async fn sign_in(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        fallback: &str,
    ) -> laravel::Result<Response> {
        self.start_sign_in(request, auth, user, remember, fallback, true)
            .await
    }

    /// [`sign_in`](Self::sign_in) after a one-time code sent to the actor was the first factor
    /// ([`PhoneAuth::verify`](crate::phone::PhoneAuth::verify)): the new-browser step does not ask
    /// for another one (D256 item 1). The two-factor challenge stays.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn sign_in_after_code(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        fallback: &str,
    ) -> laravel::Result<Response> {
        self.start_sign_in(request, auth, user, remember, fallback, false)
            .await
    }

    async fn start_sign_in(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        fallback: &str,
        ask: bool,
    ) -> laravel::Result<Response> {
        let target = crate::intended_page(request, fallback);
        let enrollment = self.store.enrollment(user).await?;
        let Some(enrollment) = enrollment else {
            if let Some(step) = &self.new_browser {
                if !ask {
                    step.registry().presents_trust(request, user).await?;
                } else if let Some(answer) =
                    step.ask(request, user, remember, &target, fallback).await?
                {
                    return Ok(answer);
                }
            }
            return self
                .complete(request, auth, user, remember, &target, None)
                .await;
        };
        if let Some(step) = &self.new_browser {
            step.give_way(request, user).await?;
        }
        if self.device_remembered(request, user).await? {
            return self
                .complete(request, auth, user, remember, &target, Some(&enrollment))
                .await;
        }
        let stale_device = request.cookie(&self.device_cookie).is_some();
        let session = request.session()?;
        session.regenerate()?;
        let id = random_token()?;
        let challenge = Challenge {
            user: serde_json::to_value(user.auth_id())?,
            remember,
            version: self.credentials(user, Some(&enrollment))?,
            target: target.as_str().to_owned(),
        };
        cache::put(
            &challenge_key(&id),
            &challenge,
            self.limits.lifetime_seconds.seconds(),
        )
        .await?;
        session.forget(SESSION_DEAD_CHALLENGE);
        session.put(SESSION_CHALLENGE, &id);
        let response = no_store(
            Redirect::to(self.challenge_page.as_str())
                .status(StatusCode::SEE_OTHER)
                .into_response(),
        );
        Ok(if stale_device {
            response.without_cookie(
                Cookie::new(self.device_cookie.clone(), "")
                    .path("/")
                    .secure(true)
                    .http_only(true)
                    .same_site(SameSite::Lax),
            )
        } else {
            response
        })
    }

    /// `POST /_xk/auth/browser` (D256): check the mailed code of the new-browser step and sign
    /// in, as [`NewBrowser::submit`](crate::new_browser::NewBrowser::submit) does without
    /// two-factor.
    ///
    /// # Errors
    ///
    /// The `422` answers of the step; without [`new_browser`](Self::new_browser); store, cache and
    /// session failures.
    pub async fn confirm_browser(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
    ) -> laravel::Result<Response> {
        let Some(step) = &self.new_browser else {
            return Err(laravel::Error::msg(
                "TwoFactor::confirm_browser needs TwoFactor::new_browser",
            ));
        };
        let passed = match step.check(request).await? {
            crate::new_browser::Checked::Answer(response) => return Ok(response),
            crate::new_browser::Checked::Passed(passed) => passed,
        };
        if self.store.enrollment(&passed.user).await?.is_some() {
            return Err(laravel::Error::msg(
                "NewBrowserAccounts::enrolled says no for an actor with two-factor",
            ));
        }
        let response = self
            .complete(
                request,
                auth,
                &passed.user,
                passed.remember,
                &passed.target,
                None,
            )
            .await?;
        step.trusted(request, &passed, response).await
    }

    async fn device_remembered(&self, request: &Request, user: &U) -> laravel::Result<bool> {
        if self.store.remember_device_for().is_none() {
            return Ok(false);
        }
        let Some(token) = request.cookie(&self.device_cookie) else {
            return Ok(false);
        };
        self.store
            .device_remembered(user, &DeviceTokenHash::of(&token))
            .await
    }

    async fn complete(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        remember: bool,
        target: &LocalHref,
        enrollment: Option<&Enrollment>,
    ) -> laravel::Result<Response> {
        if let Some(step) = &self.new_browser {
            step.discard(request.session()?).await?;
        }
        // A pending setup of any session ends with this sign-in (D155). Before the login: a
        // failed rotation leaves no session signed in under the old mark.
        cache::put(
            &signed_in_key(&actor_key(user)?),
            &random_token()?,
            SIGNED_IN_MARK_SECONDS.seconds(),
        )
        .await?;
        // A remembered browser (D255) in place of the framework's remember-me.
        let remember = match &self.sign_ins {
            Some(sign_ins) if sign_ins.remembers() => {
                auth.login(user).await?;
                sign_ins.remember(request, remember)?;
                false
            }
            _ => {
                auth.login(user).remember(remember).await?;
                remember
            }
        };
        let version = self.version(user, enrollment)?;
        let generation = self.generation(user).await?.map(|(value, _)| value);
        let session = request.session()?;
        match &generation {
            Some(generation) => session.put(SESSION_GENERATION, generation),
            None => session.forget(SESSION_GENERATION),
        }
        session.forget(SESSION_CHALLENGE);
        session.forget(SESSION_DEAD_CHALLENGE);
        session.forget(SESSION_SETUP);
        session.put(SESSION_VERSION, &version);
        session.forget(crate::sign_ins::UNJUDGED_KEY);
        let response = no_store(crate::signed_in(request, target.clone())?.into_response());
        if !remember {
            return Ok(response.without_cookie(REMEMBER_COOKIE));
        }
        // The login may have issued the actor's first remember token: read it back.
        let fresh = self
            .store
            .user(&user.auth_id())
            .await?
            .ok_or_else(|| laravel::Error::msg("the signed-in user is gone"))?;
        let companion = self.companion(&fresh, &version, generation.as_deref())?;
        Ok(response.with_cookie(Cookie::new(REMEMBER_COOKIE, companion).forever()))
    }

    /// The live challenge of this session, or `None` (and the challenge forgotten).
    async fn live_challenge(
        &self,
        request: &Request,
    ) -> laravel::Result<Option<(String, Challenge, U, Enrollment)>> {
        let session = request.session()?;
        let Some(id) = session.get::<String>(SESSION_CHALLENGE) else {
            return Ok(None);
        };
        let found = async {
            let Some(challenge) = cache::get::<Challenge>(&challenge_key(&id)).await? else {
                return Ok::<_, laravel::Error>(None);
            };
            let Ok(user_id) = serde_json::from_value::<U::Id>(challenge.user.clone()) else {
                return Ok(None);
            };
            let Some(user) = self.store.user(&user_id).await? else {
                return Ok(None);
            };
            let Some(enrollment) = self.store.enrollment(&user).await? else {
                return Ok(None);
            };
            let current = self.credentials(&user, Some(&enrollment))?;
            if !constant_time_eq(current.as_bytes(), challenge.version.as_bytes()) {
                return Ok(None);
            }
            Ok(Some((challenge, user, enrollment)))
        }
        .await?;
        match found {
            Some((challenge, user, enrollment)) => Ok(Some((id, challenge, user, enrollment))),
            None => {
                self.discard(request, &id).await?;
                Ok(None)
            }
        }
    }

    async fn discard(&self, request: &Request, id: &str) -> laravel::Result<()> {
        cache::forget(&challenge_key(id)).await?;
        cache::forget(&challenge_tries_key(id)).await?;
        let session = request.session()?;
        session.forget(SESSION_CHALLENGE);
        session.put(SESSION_DEAD_CHALLENGE, true);
        Ok(())
    }

    /// Back to the login page; with the expired message under `email` when this session had a
    /// challenge that ended.
    fn to_login(&self, request: &Request) -> laravel::Result<Response> {
        let expired = request
            .session()?
            .pull::<bool>(SESSION_DEAD_CHALLENGE)
            .unwrap_or(false);
        let redirect = Redirect::to(self.login_page.as_str()).status(StatusCode::SEE_OTHER);
        Ok(no_store(if expired {
            redirect
                .with_errors(
                    InvalidInput::new()
                        .for_form("default")
                        .with("email", crate::tr(CHALLENGE_EXPIRED)),
                )
                .into_response()
        } else {
            redirect.into_response()
        }))
    }

    /// The `auth.twofactor` form of this session's live challenge, or the answer that sends
    /// the browser back to the login page (with [`CHALLENGE_EXPIRED`] under `email` when the
    /// challenge expired or was discarded). The form names nothing of the account; it offers
    /// `recovery_code` only while codes are left, and `remember_device` only when the store
    /// offers remember-device.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn challenge_page(
        &self,
        request: &Request,
    ) -> laravel::Result<Result<Form, Response>> {
        let Some((_, _, _, enrollment)) = self.live_challenge(request).await? else {
            return Ok(Err(self.to_login(request)?));
        };
        let mut form = auth::two_factor();
        if enrollment.recovery_codes_left == 0 {
            form = form.without_field("recovery_code");
        }
        if self.store.remember_device_for().is_some() {
            form = form.remember_device();
        }
        Ok(Ok(form))
    }

    /// `POST /_xk/auth/two-factor`: check the challenge's code and sign in (D76 item 2). Put
    /// the route behind [`PageForm`](crate::PageForm) on the challenge page (and
    /// `RedirectIfAuthenticated`), so a `422` goes back to the page for an Inertia visit.
    ///
    /// - No live challenge (expired, discarded, never opened, the actor gone or changed): an
    ///   Inertia visit goes to the login page with [`CHALLENGE_EXPIRED`] under `email`, a JSON
    ///   client gets `422` under `code`.
    /// - Both or neither of `code` and `recovery_code`: `422` under `code`.
    /// - The actor is locked: the message under `email` (Inertia), `429` with `Retry-After`
    ///   (JSON).
    /// - A wrong, reused or malformed code: `422` [`CODE_INVALID`] under the submitted field;
    ///   the fifth failure discards the challenge.
    /// - Success: a new login session, the login form's `remember` applied now, a fresh history
    ///   and a full load to the page the guest wanted; a remembered device only after a TOTP
    ///   code with `remember_device` checked, when the store offers it.
    ///
    /// # Errors
    ///
    /// The `422` answers above, and store, cache and session failures.
    pub async fn challenge(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
    ) -> laravel::Result<Response> {
        match self.check_challenge(request, auth).await {
            // A plain-JSON client gets the `422` here, so it carries `no-store` too; an Inertia
            // visit keeps the error for `PageForm` (its redirect relies on `SecurityHeaders`).
            Err(error)
                if error.status() == StatusCode::UNPROCESSABLE_ENTITY
                    && Client::of(request) != Client::Inertia =>
            {
                Ok(no_store(error.into_response()))
            }
            answer => answer,
        }
    }

    async fn check_challenge(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
    ) -> laravel::Result<Response> {
        let values = read_values(request).await?;
        let Some((id, challenge, user, enrollment)) = self.live_challenge(request).await? else {
            return self.expired(request);
        };
        let tries = cache::increment_or_add(
            &challenge_tries_key(&id),
            1,
            self.limits.lifetime_seconds.seconds(),
        )
        .await?;
        if tries > self.limits.max_attempts {
            self.discard(request, &id).await?;
            return self.expired(request);
        }
        let code = text(&values, "code");
        let recovery = text(&values, "recovery_code");
        let (field, input) = match (code.is_empty(), recovery.is_empty()) {
            (false, true) => ("code", code),
            (true, false) => ("recovery_code", recovery),
            _ => {
                self.after_failure(request, &id, tries).await?;
                return Err(crate::invalid(&xitekit_core::validation_error(
                    "code",
                    crate::tr(CODE_REQUIRED),
                )));
            }
        };
        let accepted = match self
            .check_code(request, &user, &enrollment, field, &input, false)
            .await?
        {
            Ok(accepted) => accepted,
            Err(refusal) => {
                self.after_failure(request, &id, tries).await?;
                return match refusal {
                    Refusal::Invalid(error) => Err(error),
                    Refusal::Answer(response) => Ok(response),
                };
            }
        };
        cache::forget(&challenge_key(&id)).await?;
        cache::forget(&challenge_tries_key(&id)).await?;
        let target =
            LocalHref::parse(&challenge.target).unwrap_or_else(|_| self.login_page.clone());
        let mut response = self
            .complete(
                request,
                auth,
                &user,
                challenge.remember,
                &target,
                Some(&enrollment),
            )
            .await?;
        if matches!(accepted, Accepted::Totp)
            && flag(&values, auth::REMEMBER_DEVICE)
            && let Some(lifetime) = self.store.remember_device_for()
        {
            let token = random_token()?;
            let seconds = i64::try_from(lifetime.as_secs()).unwrap_or(i64::MAX);
            self.store
                .remember_device(
                    &user,
                    &DeviceTokenHash::of(&token),
                    now_seconds().saturating_add(seconds),
                )
                .await?;
            self.notify(&user, TwoFactorEvent::DeviceRemembered).await;
            response = response.with_cookie(
                Cookie::new(self.device_cookie.clone(), token)
                    .max_age(seconds.seconds())
                    .path("/")
                    .secure(true)
                    .http_only(true)
                    .same_site(SameSite::Lax),
            );
        }
        Ok(no_store(response))
    }

    async fn after_failure(&self, request: &Request, id: &str, tries: i64) -> laravel::Result<()> {
        if tries >= self.limits.max_attempts {
            self.discard(request, id).await?;
        }
        Ok(())
    }

    fn expired(&self, request: &Request) -> laravel::Result<Response> {
        if Client::of(request) == Client::Inertia {
            request.session()?.forget(SESSION_DEAD_CHALLENGE);
            return Ok(no_store(
                Redirect::to(self.login_page.as_str())
                    .status(StatusCode::SEE_OTHER)
                    .with_errors(
                        InvalidInput::new()
                            .for_form("default")
                            .with("email", crate::tr(CHALLENGE_EXPIRED)),
                    )
                    .into_response(),
            ));
        }
        Err(crate::invalid(&xitekit_core::validation_error(
            "code",
            crate::tr(CHALLENGE_EXPIRED),
        )))
    }

    /// Check a second-factor `input` under the per-actor throttle: a recovery code under
    /// `recovery_code`, else a TOTP code; with `code_or_recovery` (settings re-auth) a
    /// non-digit `code` is tried as a recovery code. `Err` is the answer to send.
    async fn check_code(
        &self,
        request: &Request,
        user: &U,
        enrollment: &Enrollment,
        field: &str,
        input: &str,
        code_or_recovery: bool,
    ) -> laravel::Result<Result<Accepted, Refusal>> {
        let actor = actor_key(user)?;
        if let Some(seconds) = reserve_attempt(&self.limits, &actor).await? {
            return Ok(Err(locked(request, seconds)));
        }
        let digits = input
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(|c| c.is_ascii_digit());
        let accepted = if field == "recovery_code" || (code_or_recovery && !digits) {
            let candidates = RecoveryCodes::candidates(&actor, input)?;
            let used = enrollment.recovery_codes_left > 0
                && self.store.consume_recovery_code(user, &candidates).await?;
            used.then_some(Accepted::Recovery)
        } else {
            match self.totp.verify(&enrollment.secret, input, now_seconds()) {
                Some(step) if self.store.accept_step(user, step).await? => Some(Accepted::Totp),
                _ => None,
            }
        };
        match accepted {
            Some(accepted) => {
                clear_failures(&actor).await?;
                if matches!(accepted, Accepted::Recovery) {
                    self.notify(user, TwoFactorEvent::RecoveryCodeUsed).await;
                }
                Ok(Ok(accepted))
            }
            None => {
                if lock_out(&self.limits, &actor).await? {
                    self.notify(user, TwoFactorEvent::LockedOut).await;
                }
                Ok(Err(Refusal::invalid(field, &crate::tr(CODE_INVALID))))
            }
        }
    }

    /// The `profile.twofactor` form of `user` (D76 item 3): the state and the actions the
    /// policy offers now, re-authenticated with `current_password`, or with `code` for an
    /// actor without a password.
    ///
    /// # Errors
    ///
    /// Store failures.
    pub async fn settings_form(&self, user: &U) -> laravel::Result<Form> {
        let state = self.state(user).await?;
        let form = if user.auth_password().is_some() {
            auth::profile_two_factor(state)
        } else {
            auth::profile_two_factor_with_code(state)
        };
        let mut form = form;
        form.endpoint.clone_from(&self.settings_endpoint);
        Ok(form)
    }

    async fn state(&self, user: &U) -> laravel::Result<TwoFactorState> {
        Ok(match self.store.enrollment(user).await? {
            None if user.auth_password().is_some() => TwoFactorState::disabled(),
            // Passwordless enrollment is spec open question 27: nothing is offered.
            None => {
                let mut state = TwoFactorState::disabled();
                state.actions.clear();
                state
            }
            Some(enrollment) => TwoFactorState::enabled(
                enrollment.recovery_codes_left,
                !self.store.required(user).await?,
            ),
        })
    }

    /// `POST {endpoint}/{action}` of the `profile.twofactor` form: `enable`, `confirm`,
    /// `recovery-codes` or `disable` (D76 item 3). Plain JSON only; every answer is
    /// `Cache-Control: no-store`.
    ///
    /// - `400` for a request with `X-Inertia` or without `X-Xitekit: 1`; `404` for another
    ///   action; `401` for a guest.
    /// - `403` with `errorBody` and no change for an action the state and policy do not offer
    ///   now (`enable` while enabled, `disable` for an actor who must use two-factor, …).
    /// - `422` under `current_password` (or `code`) when the re-authentication fails;
    ///   `429` with `Retry-After` beyond the throttles.
    /// - `enable` → `{setup}`: a pending setup bound to the actor and this session, 15
    ///   minutes, 5 failed confirms; a new `enable` replaces it, and the actor's next sign-in
    ///   through [`sign_in`](Self::sign_in) or the challenge ends it in every session (D155; a
    ///   session restored by remember-me is no sign-in here).
    /// - `confirm` with `{values: {code}}` → `{recoveryCodes}`: two-factor on, devices
    ///   revoked, the actor's other sessions signed out (the guard), `409` without a live
    ///   setup, `422` under `code` for a wrong code (throttled per actor).
    /// - `recovery-codes` → `{recoveryCodes}`: a new set, devices revoked.
    /// - `disable` → `{status: "disabled"}`: everything deleted, devices revoked.
    ///
    /// # Errors
    ///
    /// Store, cache and session failures.
    pub async fn action(
        &self,
        request: &mut Request,
        auth: &Auth<U>,
        action: &str,
    ) -> laravel::Result<Response> {
        if request.header("x-inertia").is_some()
            || request.header(crate::XITEKIT_HEADER).map(str::trim) != Some("1")
        {
            return Ok(no_store(error_body(StatusCode::BAD_REQUEST, "Bad Request")));
        }
        if !matches!(action, "enable" | "confirm" | "recovery-codes" | "disable") {
            return Ok(no_store(error_body(StatusCode::NOT_FOUND, "Not Found")));
        }
        let Some(user) = auth.user().await? else {
            return Ok(no_store(error_body(
                StatusCode::UNAUTHORIZED,
                "Unauthenticated.",
            )));
        };
        let values = read_values(request).await?;
        let state = self.state(&user).await?;
        let offered = match action {
            "enable" => state.offers(TwoFactorAction::Enable),
            "confirm" => {
                state.status == auth::TwoFactorStatus::Disabled && user.auth_password().is_some()
            }
            "recovery-codes" => state.offers(TwoFactorAction::Regenerate),
            _ => state.offers(TwoFactorAction::Disable),
        };
        if !offered {
            return Ok(no_store(error_body(
                StatusCode::FORBIDDEN,
                xitekit_core::forbidden().message.as_str(),
            )));
        }
        let answer = match action {
            "enable" => self.enable(request, auth, &user, &values).await,
            "confirm" => self.confirm(request, &user, &values).await,
            "recovery-codes" => self.regenerate(request, auth, &user, &values).await,
            _ => self.disable(request, auth, &user, &values).await,
        };
        match answer {
            Ok(response) => Ok(no_store(response)),
            Err(error) => Ok(no_store(error.into_response())),
        }
    }

    /// Re-authenticate a settings action: the current password, or a code for an actor
    /// without one.
    pub(crate) async fn reauthenticate(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Result<(), Response>> {
        if user.auth_password().is_some() {
            return check_password_field(request, auth, user, values).await;
        }
        let Some(enrollment) = self.store.enrollment(user).await? else {
            return Ok(Err(error_body(
                StatusCode::FORBIDDEN,
                xitekit_core::forbidden().message.as_str(),
            )));
        };
        let code = text(values, "code");
        if code.is_empty() {
            return Ok(Err(crate::invalid(&xitekit_core::validation_error(
                "code",
                crate::tr(CODE_REQUIRED),
            ))
            .into_response()));
        }
        match self
            .check_code(request, user, &enrollment, "code", &code, true)
            .await?
        {
            Ok(_) => Ok(Ok(())),
            Err(refusal) => Ok(Err(refusal.into_response())),
        }
    }

    /// A fresh single-use code of an actor with two-factor for a settings action: `422`
    /// under `code` when missing or wrong; `None` when the actor has no two-factor.
    pub(crate) async fn check_settings_code(
        &self,
        request: &Request,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Option<Result<(), Response>>> {
        let Some(enrollment) = self.store.enrollment(user).await? else {
            return Ok(None);
        };
        let code = text(values, "code");
        if code.is_empty() {
            return Ok(Some(Err(crate::invalid(&xitekit_core::validation_error(
                "code",
                crate::tr(CODE_REQUIRED),
            ))
            .into_response())));
        }
        Ok(Some(
            match self
                .check_code(request, user, &enrollment, "code", &code, true)
                .await?
            {
                Ok(_) => Ok(()),
                Err(refusal) => Err(refusal.into_response()),
            },
        ))
    }

    async fn enable(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Response> {
        if let Err(refusal) = self.reauthenticate(request, auth, user, values).await? {
            return Ok(refusal);
        }
        let secret = TotpSecret::generate()?;
        let setup = TwoFactorSetup::new(
            secret.to_base32(),
            self.totp.otpauth_uri(
                &secret,
                &self.store.issuer(),
                &self.store.account_name(user),
            ),
        );
        let session = request.session()?;
        if let Some(old) = session.get::<String>(SESSION_SETUP) {
            cache::forget(&setup_key(&old)).await?;
            cache::forget(&setup_tries_key(&old)).await?;
        }
        let id = random_token()?;
        let pending = PendingSetup {
            user: serde_json::to_value(user.auth_id())?,
            secret: laravel::crypt::encrypt_string(&secret.to_base32())?,
            signed_in: Some(self.signed_in_mark(&actor_key(user)?).await?),
        };
        cache::put(
            &setup_key(&id),
            &pending,
            self.limits.lifetime_seconds.seconds(),
        )
        .await?;
        session.put(SESSION_SETUP, &id);
        Ok(json_answer(&TwoFactorResponse::Setup(setup)))
    }

    /// The actor's sign-in mark, made now when there is none, its lifetime renewed (never
    /// its value, so a concurrent sign-in's new mark is never undone): a setup confirms only
    /// while the mark is unchanged.
    async fn signed_in_mark(&self, actor: &str) -> laravel::Result<String> {
        let key = signed_in_key(actor);
        for _ in 0..2 {
            cache::add(&key, random_token()?, SIGNED_IN_MARK_SECONDS.seconds()).await?;
            cache::touch(&key, SIGNED_IN_MARK_SECONDS.seconds()).await?;
            if let Some(mark) = cache::get::<String>(&key).await? {
                return Ok(mark);
            }
        }
        Err(laravel::Error::msg("the sign-in mark is gone"))
    }

    async fn confirm(
        &self,
        request: &Request,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Response> {
        let session = request.session()?;
        let conflict = || {
            error_body(
                StatusCode::CONFLICT,
                &crate::tr("The setup has expired. Start again."),
            )
        };
        let Some(id) = session.get::<String>(SESSION_SETUP) else {
            return Ok(conflict());
        };
        let actor = actor_key(user)?;
        let pending = cache::get::<PendingSetup>(&setup_key(&id)).await?;
        let signed_in = cache::get::<String>(&signed_in_key(&actor)).await?;
        let secret = pending
            .filter(|pending| {
                pending.user == serde_json::to_value(user.auth_id()).unwrap_or(Value::Null)
                    && pending.signed_in.is_some()
                    && pending.signed_in == signed_in
            })
            .and_then(|pending| laravel::crypt::decrypt_string(&pending.secret).ok())
            .and_then(|base32| TotpSecret::from_base32(&base32));
        let Some(secret) = secret else {
            cache::forget(&setup_key(&id)).await?;
            cache::forget(&setup_tries_key(&id)).await?;
            session.forget(SESSION_SETUP);
            return Ok(conflict());
        };
        let tries = cache::increment_or_add(
            &setup_tries_key(&id),
            1,
            self.limits.lifetime_seconds.seconds(),
        )
        .await?;
        let drop_setup = || async {
            cache::forget(&setup_key(&id)).await?;
            cache::forget(&setup_tries_key(&id)).await?;
            session.forget(SESSION_SETUP);
            Ok::<_, laravel::Error>(())
        };
        if tries > self.limits.max_attempts {
            drop_setup().await?;
            return Ok(conflict());
        }
        if let Some(seconds) = reserve_attempt(&self.limits, &actor).await? {
            return Ok(crate::too_many_attempts(seconds));
        }
        let code = text(values, "code");
        let Some(step) = self.totp.verify(&secret, &code, now_seconds()) else {
            if tries >= self.limits.max_attempts {
                drop_setup().await?;
            }
            if lock_out(&self.limits, &actor).await? {
                self.notify(user, TwoFactorEvent::LockedOut).await;
            }
            return Ok(crate::invalid(&xitekit_core::validation_error(
                "code",
                crate::tr(CODE_INVALID),
            ))
            .into_response());
        };
        clear_failures(&actor).await?;
        // Claim the setup before enabling: of two parallel confirms only one enables and
        // shows codes, the other gets `409` (no dead set of codes on screen).
        let claimed = cache::add(
            &format!("{}:claim", setup_key(&id)),
            true,
            self.limits.lifetime_seconds.seconds(),
        )
        .await?;
        drop_setup().await?;
        if !claimed {
            return Ok(conflict());
        }
        let codes = RecoveryCodes::generate(&actor)?;
        self.store
            .enable(
                user,
                NewEnrollment {
                    secret: secret.clone(),
                    accepted_step: step,
                    recovery_codes: codes.hashes,
                },
            )
            .await?;
        self.store.forget_devices(user).await?;
        let enrollment = Enrollment::new(secret, u8::try_from(codes.codes.len()).unwrap_or(0));
        let response = self.rebind(request, user, Some(&enrollment)).await?;
        self.sign_ins_ended(request, user).await?;
        self.notify(user, TwoFactorEvent::Enabled).await;
        Ok(response(json_answer(&TwoFactorResponse::RecoveryCodes(
            codes.codes,
        ))))
    }

    async fn regenerate(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Response> {
        if let Err(refusal) = self.reauthenticate(request, auth, user, values).await? {
            return Ok(refusal);
        }
        let codes = RecoveryCodes::generate(&actor_key(user)?)?;
        self.store
            .replace_recovery_codes(user, codes.hashes)
            .await?;
        self.store.forget_devices(user).await?;
        self.notify(user, TwoFactorEvent::RecoveryCodesRegenerated)
            .await;
        Ok(json_answer(&TwoFactorResponse::RecoveryCodes(codes.codes)))
    }

    async fn disable(
        &self,
        request: &Request,
        auth: &Auth<U>,
        user: &U,
        values: &Map<String, Value>,
    ) -> laravel::Result<Response> {
        if let Err(refusal) = self.reauthenticate(request, auth, user, values).await? {
            return Ok(refusal);
        }
        self.store.disable(user).await?;
        self.store.forget_devices(user).await?;
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.forget_browsers(request, user).await?;
        }
        let response = self.rebind(request, user, None).await?;
        self.notify(user, TwoFactorEvent::Disabled).await;
        Ok(response(json_answer(&TwoFactorResponse::Disabled)))
    }

    /// Bind this session (and its remember-me companion, when the browser has one) to the new
    /// enrollment version; every other session of the actor no longer matches.
    async fn rebind(
        &self,
        request: &Request,
        user: &U,
        enrollment: Option<&Enrollment>,
    ) -> laravel::Result<impl FnOnce(Response) -> Response + use<U, S>> {
        let version = self.version(user, enrollment)?;
        let generation = self.generation(user).await?.map(|(value, _)| value);
        request.session()?.put(SESSION_VERSION, &version);
        let companion = request
            .cookie(REMEMBER_COOKIE)
            .map(|_| self.companion(user, &version, generation.as_deref()))
            .transpose()?;
        Ok(move |response: Response| match companion {
            Some(companion) => {
                response.with_cookie(Cookie::new(REMEMBER_COOKIE, companion).forever())
            }
            None => response,
        })
    }

    /// The session guard (D76 items 2 and 7), for a `#[middleware]` of the application on
    /// every signed-in route (after the session and before the handlers):
    ///
    /// ```ignore
    /// #[laravel::http::middleware]
    /// pub async fn two_factor(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    ///     two_factor_flows().guard(&auth, request, next).await
    /// }
    /// ```
    ///
    /// - A session of an enrolled actor that was not signed in through [`sign_in`] under the
    ///   current enrollment is signed out: pages go to the login page with a full load, other
    ///   calls get `401`. A remember-me sign-in passes when its companion cookie (issued by
    ///   `sign_in`) matches; the first request of such a session clears the history of the
    ///   next page and ends the session's locked-state tokens (D135), which needs Inertia's
    ///   middleware to run before the guard.
    /// - When the policy requires two-factor and the actor has none, only the settings page,
    ///   the settings endpoint and the [`allow`](Self::allow)ed paths pass: pages redirect to
    ///   the settings page, other calls get `403` with `errorBody`.
    ///
    /// # Errors
    ///
    /// Store and session failures.
    ///
    /// [`sign_in`]: Self::sign_in
    pub async fn guard(
        &self,
        auth: &Auth<U>,
        request: Request,
        next: Next,
    ) -> laravel::Result<Response> {
        let Some(user) = auth.user().await? else {
            return Ok(next.run(request).await);
        };
        let enrollment = self.store.enrollment(&user).await?;
        let version = self.version(&user, enrollment.as_ref())?;
        let stored = self.generation(&user).await?;
        let generation = stored.as_ref().map(|(value, _)| value.as_str());
        let session = request.session()?;
        let companion = self.companion(&user, &version, generation)?;
        let remembered = request
            .cookie(REMEMBER_COOKIE)
            .is_some_and(|cookie| constant_time_eq(cookie.as_bytes(), companion.as_bytes()));
        let held = session.get::<String>(SESSION_GENERATION);
        // An impersonating session is its impersonator's sign-in (D254 item 4): the registry ends
        // it with that one, and a generation of the impersonated user does not.
        let impersonated = match &self.sign_ins {
            Some(sign_ins) => sign_ins.impersonated(&request)?,
            None => false,
        };
        let ended = match &stored {
            _ if impersonated => false,
            // A session that held a generation the store no longer has: fail closed.
            None => held.is_some(),
            Some((value, kept)) => {
                let current = held
                    .as_ref()
                    .is_some_and(|held| constant_time_eq(held.as_bytes(), value.as_bytes()));
                let keeper =
                    constant_time_eq(kept_session(&session.id())?.as_bytes(), kept.as_bytes());
                !current && !keeper && !remembered
            }
        };
        if ended {
            // Another session ended this one (D215 item 6): only this session ends.
            session.invalidate()?;
            return Ok(self
                .signed_out(&request)
                .without_cookie(REMEMBER_WEB_COOKIE)
                .without_cookie(REMEMBER_COOKIE));
        }
        if let Some((generation, _)) = &stored
            && !impersonated
        {
            let current = held
                .as_ref()
                .is_some_and(|held| constant_time_eq(held.as_bytes(), generation.as_bytes()));
            if !current {
                session.put(SESSION_GENERATION, generation);
            }
        }
        let bound = session
            .get::<String>(SESSION_VERSION)
            .is_some_and(|bound| constant_time_eq(bound.as_bytes(), version.as_bytes()));
        // A browser that came back brings the state its sign-in passed (D255 item 3): with any
        // other it is over, also when the actor has no second factor now. It may have come back in
        // an earlier request, on a page without this guard.
        let came_back = session.has(crate::sign_ins::UNJUDGED_KEY);
        if bound && came_back {
            session.forget(crate::sign_ins::UNJUDGED_KEY);
        }
        if !bound {
            let other_state = came_back && session.get::<String>(SESSION_VERSION).is_some();
            if other_state || enrollment.is_some() && !remembered {
                // End only this session: `Auth::logout` would rotate the remember token and
                // sign the actor out of every device, which a stale session must not be able
                // to do.
                session.invalidate()?;
                return Ok(self
                    .signed_out(&request)
                    .without_cookie(REMEMBER_WEB_COOKIE)
                    .without_cookie(REMEMBER_COOKIE));
            }
            if session.get::<String>(SESSION_VERSION).is_some() {
                // A stale version (two-factor changed on another device): rebind.
                session.put(SESSION_VERSION, &version);
            } else if laravel::inertia::clear_history().is_ok() {
                // Never bound: signed in without `sign_in`, such as by a remember-me cookie
                // after the browser restarted. Its first page clears the history, as a sign-in
                // answer does (D135). Without Inertia's middleware in front of the guard the
                // session stays unbound and is re-checked on every request.
                crate::revoke_locked_states(&request)?;
                session.put(SESSION_VERSION, &version);
            }
        }
        if enrollment.is_none()
            && !self.allows(request.path())
            && self.store.required(&user).await?
        {
            return Ok(self.confined(&request));
        }
        Ok(next.run(request).await)
    }

    fn allows(&self, path: &str) -> bool {
        let under = |base: &str| {
            let base = base.strip_suffix('/').unwrap_or(base);
            path.strip_prefix(base)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        path == self.settings_page.as_str()
            || under(&self.settings_endpoint)
            || self.allowed.iter().any(|allowed| under(allowed))
    }

    /// The guard's own answers are `no-store` (D76 item 8): the route-level `NoStore` of the
    /// two-factor routes never sees them.
    fn signed_out(&self, request: &Request) -> Response {
        no_store(match Client::of(request) {
            Client::Json => error_body(StatusCode::UNAUTHORIZED, "Unauthenticated."),
            Client::Inertia => crate::signed_out(self.login_page.clone())
                .map_or_else(|error| error.into_response(), IntoResponse::into_response),
            Client::Document => Redirect::to(self.login_page.as_str()).into_response(),
        })
    }

    fn confined(&self, request: &Request) -> Response {
        let page = matches!(Client::of(request), Client::Inertia | Client::Document)
            && request.method() == laravel::http::Method::GET;
        no_store(if page {
            Redirect::to(self.settings_page.as_str()).into_response()
        } else {
            error_body(
                StatusCode::FORBIDDEN,
                xitekit_core::forbidden().message.as_str(),
            )
        })
    }
}

/// Whether the guest session waits for a further step of a sign-in.
pub(crate) async fn step_pending(session: &laravel::session::Session) -> laravel::Result<bool> {
    Ok(match session.get::<String>(SESSION_CHALLENGE) {
        Some(id) => cache::has(&challenge_key(&id)).await?,
        None => false,
    } || crate::phone::code_pending(session)
        || crate::social::flow_pending(session).await?
        || crate::new_browser::pending(session).await?)
}

fn kept_session(id: &str) -> laravel::Result<String> {
    Ok(keyed_hex(
        &app_key()?,
        &[b"xitekit.2fa.kept", id.as_bytes()],
    ))
}

fn generation_key(actor: &str) -> String {
    format!("xk2fa:generation:{actor}")
}

fn challenge_key(id: &str) -> String {
    format!("xk2fa:challenge:{id}")
}

fn challenge_tries_key(id: &str) -> String {
    format!("xk2fa:challenge:{id}:tries")
}

fn setup_key(id: &str) -> String {
    format!("xk2fa:setup:{id}")
}

fn setup_tries_key(id: &str) -> String {
    format!("xk2fa:setup:{id}:tries")
}

/// How long an actor's sign-in mark lives without a sign-in or `enable` renewing it.
const SIGNED_IN_MARK_SECONDS: i64 = 400 * 24 * 60 * 60;

/// A random mark of the actor's latest sign-in (D155).
fn signed_in_key(actor: &str) -> String {
    format!("xk2fa:signed-in:{actor}")
}

fn actor_fails_key(actor: &str) -> String {
    format!("xk2fa:fails:{actor}")
}

fn actor_until_key(actor: &str) -> String {
    format!("xk2fa:fails:{actor}:until")
}

fn actor_lock_key(actor: &str) -> String {
    format!("xk2fa:fails:{actor}:lock")
}

/// Failures toward the next lockout; an accepted code forgets them (D191).
fn actor_strikes_key(actor: &str) -> String {
    format!("xk2fa:fails:{actor}:strikes")
}

/// Lockouts served, which lengthen the next one; an accepted code keeps them.
fn actor_level_key(actor: &str) -> String {
    format!("xk2fa:fails:{actor}:level")
}

/// How long the lockout of `level` (1 and up) lasts from the failure that caused it: the
/// window, doubled per level beyond the first, capped at [`LOCKOUT_MAX_SECONDS`].
fn lockout_seconds(limits: &TwoFactorLimits, level: i64) -> i64 {
    let doublings = u32::try_from(level.saturating_sub(1).clamp(0, 16)).unwrap_or(16);
    limits
        .window_seconds
        .saturating_mul(1_i64 << doublings)
        .min(LOCKOUT_MAX_SECONDS)
}

/// Count one second-factor attempt of `actor` before it is evaluated, so parallel requests
/// never get more than `limits.max_failures` evaluations a window. `Some(seconds)` when the actor
/// is locked: the attempt is neither evaluated nor counted.
pub(crate) async fn reserve_attempt(
    limits: &TwoFactorLimits,
    actor: &str,
) -> laravel::Result<Option<u64>> {
    if let Some(seconds) = locked_for(actor).await? {
        return Ok(Some(seconds));
    }
    let now = now_seconds();
    let window = limits.window_seconds.seconds();
    let count = cache::increment_or_add(&actor_fails_key(actor), 1, window).await?;
    let until = now + limits.window_seconds;
    if count == 1 {
        cache::put(&actor_until_key(actor), until, window).await?;
    } else {
        cache::add(&actor_until_key(actor), until, window).await?;
    }
    if count > limits.max_failures {
        cache::increment(&actor_fails_key(actor), -1).await?;
        let until = cache::get::<i64>(&actor_until_key(actor))
            .await?
            .unwrap_or(until);
        return Ok(Some(seconds_until(until, now)));
    }
    Ok(None)
}

/// The seconds left of the lock of `actor`, if there is one.
pub(crate) async fn locked_for(actor: &str) -> laravel::Result<Option<u64>> {
    let now = now_seconds();
    Ok(cache::get::<i64>(&actor_lock_key(actor))
        .await?
        .filter(|until| *until > now)
        .map(|until| seconds_until(until, now)))
}

/// Forget everything that [`reserve_attempt`] and [`lock_out`] keep of `actor`.
pub(crate) async fn lift_lock(actor: &str) -> laravel::Result<()> {
    for key in [
        actor_fails_key(actor),
        actor_until_key(actor),
        actor_lock_key(actor),
        actor_strikes_key(actor),
        actor_level_key(actor),
    ] {
        cache::forget(&key).await?;
    }
    Ok(())
}

/// Where a right first factor led.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextStep {
    /// The two-factor challenge.
    Challenge,
    /// The mailed code of D256.
    NewBrowser,
}

/// The session's pending challenge gives way to another step.
pub(crate) fn forget_challenge(session: &laravel::session::Session) {
    session.forget(SESSION_CHALLENGE);
    session.forget(SESSION_DEAD_CHALLENGE);
}

fn seconds_until(until: i64, now: i64) -> u64 {
    u64::try_from((until - now).max(1)).unwrap_or(1)
}

/// After a failed code: count it toward the next lockout; every `limits.max_failures`th failure
/// since the last accepted code (D191), within [`LOCKOUT_MEMORY_SECONDS`] of the previous one,
/// locks the actor's checks for [`lockout_seconds`] of the next level. `true` for the one
/// failure that caused a lockout (the increment is atomic, so parallel failures cannot both
/// see it).
pub(crate) async fn lock_out(limits: &TwoFactorLimits, actor: &str) -> laravel::Result<bool> {
    let memory = LOCKOUT_MEMORY_SECONDS.seconds();
    let strikes = cache::increment_or_add(&actor_strikes_key(actor), 1, memory).await?;
    cache::touch(&actor_strikes_key(actor), memory).await?;
    cache::touch(&actor_level_key(actor), memory).await?;
    if strikes % limits.max_failures != 0 {
        return Ok(false);
    }
    let level = cache::increment_or_add(&actor_level_key(actor), 1, memory).await?;
    let seconds = lockout_seconds(limits, level);
    let until = now_seconds() + seconds;
    cache::put(&actor_lock_key(actor), until, seconds.seconds()).await?;
    Ok(true)
}

/// After an accepted code: clear the actor's failure count, its window and the failures toward
/// the next lockout (D191: a successful check clears the count, on the challenge and on
/// confirm). A lock in force and the lockouts already served stay, so a later lockout still
/// lengthens.
pub(crate) async fn clear_failures(actor: &str) -> laravel::Result<()> {
    cache::forget(&actor_fails_key(actor)).await?;
    cache::forget(&actor_until_key(actor)).await?;
    cache::forget(&actor_strikes_key(actor)).await?;
    Ok(())
}

/// A refused second-factor check: a `422` (an error, so behind `PageForm` an Inertia visit
/// goes back to the form) or a finished answer (`429`).
enum Refusal {
    Invalid(laravel::Error),
    Answer(Response),
}

impl Refusal {
    fn invalid(field: &str, message: &str) -> Self {
        Self::Invalid(crate::invalid(&xitekit_core::validation_error(
            field, message,
        )))
    }

    fn into_response(self) -> Response {
        match self {
            Self::Invalid(error) => error.into_response(),
            Self::Answer(response) => response,
        }
    }
}

/// The answer of a locked actor: the message under `email` for an Inertia visit (D27), else
/// `429` with `Retry-After` (D26).
fn locked(request: &Request, seconds: u64) -> Refusal {
    if Client::of(request) == Client::Inertia {
        return Refusal::invalid(crate::THROTTLE_FIELD, &crate::throttle_message(seconds));
    }
    Refusal::Answer(no_store(crate::too_many_attempts(seconds)))
}

pub(crate) async fn read_values(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    request.load_input().await?;
    let body = request
        .content()
        .filter(|bytes| !bytes.is_empty())
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok());
    Ok(match body {
        Some(Value::Object(mut body)) => match body.remove("values") {
            Some(Value::Object(values)) => values,
            _ => body,
        },
        _ => Map::new(),
    })
}

/// The `current_password` of a settings action, throttled on the failed-password counter of
/// every prompt (D253 item 5, D254 item 6): `422` under `current_password` when wrong.
pub(crate) async fn check_password_field<U: Authenticatable>(
    request: &Request,
    auth: &Auth<U>,
    user: &U,
    values: &Map<String, Value>,
) -> laravel::Result<Result<(), Response>> {
    let attempts = crate::confirm::PasswordAttempts::of(request, user)?;
    if let Err(seconds) = attempts.reserve().await? {
        return Ok(Err(crate::too_many_attempts(seconds)));
    }
    let password = values
        .get("current_password")
        .and_then(Value::as_str)
        .unwrap_or("");
    if password.is_empty() || !auth.check_password(&Password::from(password)).await? {
        return Ok(Err(crate::invalid(&xitekit_core::validation_error(
            "current_password",
            crate::tr(PASSWORD_INVALID),
        ))
        .into_response()));
    }
    attempts.passed().await?;
    Ok(Ok(()))
}

pub(crate) fn text(values: &Map<String, Value>, name: &str) -> String {
    values
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_owned()
}

pub(crate) fn flag(values: &Map<String, Value>, name: &str) -> bool {
    values.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn error_body(status: StatusCode, message: &str) -> Response {
    (status, Json(xitekit_core::ErrorBody::new(message))).into_response()
}

fn json_answer(answer: &TwoFactorResponse) -> Response {
    match serde_json::to_value(answer) {
        Ok(body) => Json(body).into_response(),
        Err(_) => error_body(StatusCode::INTERNAL_SERVER_ERROR, "Server Error"),
    }
}

pub(crate) fn no_store(response: Response) -> Response {
    response.with_header("cache-control", "no-store")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(ascii: &[u8]) -> TotpSecret {
        TotpSecret(ascii.to_vec())
    }

    /// RFC 6238 Appendix B.
    #[test]
    fn rfc_6238_vectors() {
        let sha1 = secret(b"12345678901234567890");
        let sha256 = secret(b"12345678901234567890123456789012");
        let sha512 = secret(b"1234567890123456789012345678901234567890123456789012345678901234");
        let cases: [(i64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        for (time, one, two, five) in cases {
            let step = Totp::step_at(time);
            let eight = Totp::new().eight_digits();
            assert_eq!(eight.code(&sha1, step), one);
            assert_eq!(
                eight.algorithm(TotpAlgorithm::Sha256).code(&sha256, step),
                two
            );
            assert_eq!(
                eight.algorithm(TotpAlgorithm::Sha512).code(&sha512, step),
                five
            );
            assert_eq!(Totp::new().code(&sha1, step), one[2..]);
        }
    }

    #[test]
    fn verification_window_and_input() {
        let secret = secret(b"12345678901234567890");
        let totp = Totp::new();
        let now = 1_111_111_111;
        let step = Totp::step_at(now);
        for (offset, expected) in [(-1i64, true), (0, true), (1, true), (-2, false), (2, false)] {
            let at = step.checked_add_signed(offset).unwrap();
            let code = totp.code(&secret, at);
            assert_eq!(
                totp.verify(&secret, &code, now).is_some(),
                expected,
                "{offset}"
            );
            if expected {
                assert_eq!(totp.verify(&secret, &code, now), Some(at));
            }
        }
        let code = totp.code(&secret, step);
        let spaced = format!("{} {}", &code[..3], &code[3..]);
        assert_eq!(totp.verify(&secret, &spaced, now), Some(step));
        assert_eq!(totp.verify(&secret, &format!("{code}0"), now), None);
        assert_eq!(totp.verify(&secret, "abcdef", now), None);
        assert_eq!(totp.verify(&secret, "", now), None);
    }

    #[test]
    fn base32_round_trip_and_spec_setup() {
        let secret = TotpSecret::generate().unwrap();
        let text = secret.to_base32();
        assert_eq!(text.len(), 32);
        assert_eq!(TotpSecret::from_base32(&text), Some(secret.clone()));
        assert_eq!(base32_encode(b"Hello!\xde\xad\xbe\xef"), "JBSWY3DPEHPK3PXP");
        assert!(
            TotpSecret::from_base32("JBSWY3DPEHPK3PXP").is_none(),
            "80 bits"
        );
        assert!(TotpSecret::from_base32("jbswy3dpehpk3pxpjbswy3dpehpk3pxp").is_none());
        assert!(!format!("{secret:?}").contains(&text));

        let uri = Totp::new().otpauth_uri(&secret, "Example App", "user@example.test");
        let setup = TwoFactorSetup::new(text, uri.clone());
        assert_eq!(setup.problem(), None, "{uri}");
        assert!(uri.starts_with("otpauth://totp/Example%20App:user%40example.test?secret="));
        let hostile = Totp::new().otpauth_uri(&secret, "A/B?c#d", "x y&secret=Z");
        assert_eq!(
            TwoFactorSetup::new(secret.to_base32(), hostile).problem(),
            None
        );
    }

    #[test]
    fn lockouts_double_up_to_the_cap() {
        let minutes = |level| lockout_seconds(&TwoFactorLimits::default(), level) / 60;
        assert_eq!(
            [2, 3, 4, 5, 6, 40, i64::MAX].map(minutes),
            [30, 60, 120, 240, 240, 240, 240]
        );
        assert_eq!(
            lockout_seconds(&TwoFactorLimits::default(), 1),
            ACTOR_WINDOW_SECONDS
        );
    }

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq(b"123456", b"123456"));
        assert!(!constant_time_eq(b"123456", b"123457"));
        assert!(!constant_time_eq(b"123456", b"12345"));
    }
}

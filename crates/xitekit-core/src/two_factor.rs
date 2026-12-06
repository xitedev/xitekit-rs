//! Two-factor authentication on the wire (D76): the state on a `profile.twofactor` form and the
//! answers of its actions. Re-exported from [`crate::auth`].
//!
//! The setup (`secret`, `otpauthUri`) and recovery codes are secrets created for the user and
//! shown once (D74 §5): they travel only in a [`TwoFactorResponse`], a plain-JSON answer with
//! `Cache-Control: no-store`, never in a page. Their `Debug` output is redacted.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::serde_util::wire_enum;

wire_enum! {
    /// `twoFactor.status`.
    pub enum TwoFactorStatus {
        /// Two-factor is off.
        Disabled = "disabled",
        /// Two-factor is on (confirmed).
        Enabled = "enabled",
    }
}

wire_enum! {
    /// An action the server offers on a `profile.twofactor` form now (`twoFactor.actions`).
    pub enum TwoFactorAction {
        /// `POST {endpoint}/enable`, then `/confirm` (only while disabled).
        Enable = "enable",
        /// `POST {endpoint}/disable` (only while enabled, and not for an actor the policy
        /// requires to use two-factor).
        Disable = "disable",
        /// `POST {endpoint}/recovery-codes` (only while enabled).
        Regenerate = "regenerate",
    }
}

/// Most recovery codes in one set, and so the largest `recoveryCodesLeft`.
pub const MAX_RECOVERY_CODES: usize = 16;
/// Fewest recovery codes in one set.
pub const MIN_RECOVERY_CODES: usize = 8;

/// The actor's two-factor state on a `profile.twofactor` form
/// (`form.schema.json#/$defs/twoFactorState`). It carries no secret.
///
/// `disabled` offers at most `enable`; `enabled` offers `disable` and `regenerate`, either,
/// both or neither. An action the policy forbids is absent, and the server refuses it when it
/// is posted anyway (`403`).
/// Serializing and reading check [`problem`](Self::problem).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TwoFactorState {
    /// Whether two-factor is on.
    pub status: TwoFactorStatus,
    /// What the actor may do now.
    pub actions: Vec<TwoFactorAction>,
    /// Unused recovery codes, only when enabled.
    pub recovery_codes_left: Option<u8>,
}

impl TwoFactorState {
    /// Two-factor is off; `enable` is offered.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            status: TwoFactorStatus::Disabled,
            actions: vec![TwoFactorAction::Enable],
            recovery_codes_left: None,
        }
    }

    /// Two-factor is on with `codes_left` unused recovery codes; `disable` (when `may_disable`)
    /// and `regenerate` are offered.
    #[must_use]
    pub fn enabled(codes_left: u8, may_disable: bool) -> Self {
        let mut actions = Vec::new();
        if may_disable {
            actions.push(TwoFactorAction::Disable);
        }
        actions.push(TwoFactorAction::Regenerate);
        Self {
            status: TwoFactorStatus::Enabled,
            actions,
            recovery_codes_left: Some(codes_left),
        }
    }

    /// Whether `action` is offered now.
    #[must_use]
    pub fn offers(&self, action: TwoFactorAction) -> bool {
        self.actions.contains(&action)
    }

    /// The schema rules of the state, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.actions.len() > 2 {
            return Some("`twoFactor.actions` lists more than two actions (D76)".into());
        }
        if self
            .actions
            .iter()
            .enumerate()
            .any(|(at, action)| self.actions[..at].contains(action))
        {
            return Some("`twoFactor.actions` repeats an action (D76)".into());
        }
        match self.status {
            TwoFactorStatus::Disabled => {
                if self
                    .actions
                    .iter()
                    .any(|action| *action != TwoFactorAction::Enable)
                {
                    return Some("a disabled `twoFactor` offers only `enable` (D76)".into());
                }
                if self.recovery_codes_left.is_some() {
                    return Some("a disabled `twoFactor` has no `recoveryCodesLeft` (D76)".into());
                }
            }
            TwoFactorStatus::Enabled => {
                if self.offers(TwoFactorAction::Enable) {
                    return Some("an enabled `twoFactor` does not offer `enable` (D76)".into());
                }
            }
        }
        if self
            .recovery_codes_left
            .is_some_and(|left| usize::from(left) > MAX_RECOVERY_CODES)
        {
            return Some(format!(
                "`twoFactor.recoveryCodesLeft` is above {MAX_RECOVERY_CODES} (D76)"
            ));
        }
        None
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TwoFactorStateOut<'a> {
    status: TwoFactorStatus,
    actions: &'a [TwoFactorAction],
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_codes_left: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TwoFactorStateIn {
    status: TwoFactorStatus,
    actions: Vec<TwoFactorAction>,
    #[serde(default, deserialize_with = "present")]
    recovery_codes_left: Option<Option<u8>>,
}

impl Serialize for TwoFactorState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        TwoFactorStateOut {
            status: self.status,
            actions: &self.actions,
            recovery_codes_left: self.recovery_codes_left,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TwoFactorState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let wire = TwoFactorStateIn::deserialize(deserializer)?;
        let state = Self {
            status: wire.status,
            actions: wire.actions,
            recovery_codes_left: not_null(wire.recovery_codes_left).map_err(D::Error::custom)?,
        };
        match state.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(state),
        }
    }
}

/// A field that, when present, holds a value: `Some(None)` marks an explicit `null`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

fn not_null<T>(field: Option<Option<T>>) -> Result<Option<T>, &'static str> {
    match field {
        Some(None) => Err("a two-factor field is `null` instead of absent (D76)"),
        Some(value) => Ok(value),
        None => Ok(None),
    }
}

/// The setup of a pending enrollment (`auth.schema.json#/$defs/twoFactorSetup`): the base32
/// secret for manual entry and its `otpauth://` key URI, from which the renderer draws the QR
/// code locally. Serializing and reading check [`problem`](Self::problem).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TwoFactorSetup {
    /// RFC 4648 base32 key without padding, uppercase.
    pub secret: String,
    /// `otpauth://totp/{issuer}:{account}?secret=…&issuer=…`.
    pub otpauth_uri: String,
}

impl std::fmt::Debug for TwoFactorSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwoFactorSetup").finish_non_exhaustive()
    }
}

impl TwoFactorSetup {
    /// A setup from the secret and its URI. Serializing an inconsistent one fails.
    pub fn new(secret: impl Into<String>, otpauth_uri: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
            otpauth_uri: otpauth_uri.into(),
        }
    }

    /// The schema and `check:schema` rules (D76), or `None` when the setup conforms: a whole
    /// unpadded base32 secret of 32 to 128 characters; a URI of the `otpauth://totp/` form whose
    /// parameters, percent-decoded and with names compared case-insensitively, are only
    /// `secret` (once, equal to `secret`), `issuer`, `algorithm` (`SHA1`, `SHA256`, `SHA512`),
    /// `digits` (6, 8) and `period` (30), each at most once.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let secret = &self.secret;
        if !(32..=128).contains(&secret.len())
            || !secret
                .bytes()
                .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b))
        {
            return Some("`setup.secret` is not 32 to 128 base32 characters (D76)".into());
        }
        if ![0, 2, 4, 5, 7].contains(&(secret.len() % 8)) {
            return Some("`setup.secret` is not a whole unpadded base32 key (D76)".into());
        }
        let uri = &self.otpauth_uri;
        let Some(rest) = uri.strip_prefix("otpauth://totp/") else {
            return Some("`setup.otpauthUri` is not an `otpauth://totp/` URI (D76)".into());
        };
        let Some((label, query)) = rest.split_once('?') else {
            return Some("`setup.otpauthUri` has no parameters (D76)".into());
        };
        // ECMAScript `\s` also counts U+FEFF.
        let blank = |c: char| c.is_whitespace() || c == '\u{feff}';
        if uri.len() > 2048
            || label.is_empty()
            || label.contains(|c: char| blank(c) || matches!(c, '?' | '#' | '/'))
            || query.contains(|c: char| blank(c) || c == '#')
        {
            return Some("`setup.otpauthUri` does not match the key URI pattern (D76)".into());
        }
        let mut seen: Vec<(String, String)> = Vec::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let (Some(name), Some(value)) = (percent_decode(name), percent_decode(value)) else {
                return Some("`setup.otpauthUri` has invalid percent-encoding (D76)".into());
            };
            let name = name.to_lowercase();
            let allowed = match name.as_str() {
                "secret" | "issuer" => true,
                "algorithm" => matches!(value.as_str(), "SHA1" | "SHA256" | "SHA512"),
                "digits" => matches!(value.as_str(), "6" | "8"),
                "period" => value == "30",
                // Never quote a name or value: a broken URI may carry the secret anywhere.
                _ => {
                    return Some(
                        "`setup.otpauthUri` has a parameter that is not allowed (D76)".into(),
                    );
                }
            };
            if !allowed {
                return Some(format!(
                    "`setup.otpauthUri` has a `{name}` value that is not allowed (D76)"
                ));
            }
            if seen.iter().any(|(seen, _)| *seen == name) {
                return Some(format!(
                    "`setup.otpauthUri` repeats the parameter `{name}` (D76)"
                ));
            }
            seen.push((name, value));
        }
        let uri_secret = seen
            .iter()
            .find(|(name, _)| name == "secret")
            .map(|(_, value)| value);
        if uri_secret != Some(secret) {
            return Some("`setup.otpauthUri` secret differs from `setup.secret` (D76)".into());
        }
        None
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TwoFactorSetupOut<'a> {
    secret: &'a str,
    otpauth_uri: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TwoFactorSetupIn {
    secret: String,
    otpauth_uri: String,
}

impl Serialize for TwoFactorSetup {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        TwoFactorSetupOut {
            secret: &self.secret,
            otpauth_uri: &self.otpauth_uri,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TwoFactorSetup {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let wire = TwoFactorSetupIn::deserialize(deserializer)?;
        let setup = Self::new(wire.secret, wire.otpauth_uri);
        match setup.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(setup),
        }
    }
}

/// `decodeURIComponent`: `%XX` sequences to bytes, which must be UTF-8; `None` for a broken
/// sequence.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A recovery code as compared (D76 item 4): whitespace and hyphens removed, lowercased.
#[must_use]
pub fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The rules of one set of recovery codes (D76 item 4 and `check:schema`), or `None`.
#[must_use]
pub fn recovery_codes_problem(codes: &[String]) -> Option<String> {
    if !(MIN_RECOVERY_CODES..=MAX_RECOVERY_CODES).contains(&codes.len()) {
        return Some(format!(
            "a set has {} recovery codes, not {MIN_RECOVERY_CODES} to {MAX_RECOVERY_CODES} (D76)",
            codes.len()
        ));
    }
    let mut normalized: Vec<String> = Vec::with_capacity(codes.len());
    for code in codes {
        let groups_ok = code
            .split('-')
            .all(|group| group.len() >= 4 && group.bytes().all(|b| b.is_ascii_alphanumeric()));
        if !(10..=64).contains(&code.len()) || !groups_ok {
            return Some(
                "a recovery code is not 10 to 64 characters in hyphen-separated groups of at \
                 least 4 letters or digits (D76)"
                    .into(),
            );
        }
        let bare = normalize_recovery_code(code);
        let first = bare.chars().next();
        if bare.len() < 10
            || !bare.bytes().any(|b| b.is_ascii_lowercase())
            || !bare.bytes().any(|b| b.is_ascii_digit())
            || bare.chars().all(|c| Some(c) == first)
        {
            return Some(
                "a recovery code needs at least 10 letters or digits, both kinds, and not one \
                 repeated character (D76)"
                    .into(),
            );
        }
        if normalized.contains(&bare) {
            return Some("a recovery code repeats another after normalization (D76)".into());
        }
        normalized.push(bare);
    }
    None
}

/// The answer of a `profile.twofactor` action (`auth.schema.json#/$defs/twoFactorResponse`):
/// exactly one of `setup` (answers `enable`), `recoveryCodes` (answers `confirm` and
/// `recovery-codes`) or `status: "disabled"` (answers `disable`). Send it only as a plain-JSON
/// answer with `Cache-Control: no-store`; it fails to serialize when the setup or the codes
/// break the D76 rules. `Debug` shows no secret.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TwoFactorResponse {
    /// A pending enrollment.
    Setup(TwoFactorSetup),
    /// A fresh set of recovery codes, shown once.
    RecoveryCodes(Vec<String>),
    /// Two-factor was turned off.
    Disabled,
}

impl std::fmt::Debug for TwoFactorResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Setup(_) => f.write_str("TwoFactorResponse::Setup([redacted])"),
            Self::RecoveryCodes(codes) => write!(
                f,
                "TwoFactorResponse::RecoveryCodes([{} redacted])",
                codes.len()
            ),
            Self::Disabled => f.write_str("TwoFactorResponse::Disabled"),
        }
    }
}

impl TwoFactorResponse {
    /// The rules of the answer, or `None` when it conforms.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match self {
            Self::Setup(setup) => setup.problem(),
            Self::RecoveryCodes(codes) => recovery_codes_problem(codes),
            Self::Disabled => None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TwoFactorResponseOut<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<&'a TwoFactorSetup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_codes: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<TwoFactorStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TwoFactorResponseIn {
    #[serde(default, deserialize_with = "present")]
    setup: Option<Option<TwoFactorSetup>>,
    #[serde(default, deserialize_with = "present")]
    recovery_codes: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "present")]
    status: Option<Option<TwoFactorStatus>>,
}

impl Serialize for TwoFactorResponse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(problem) = self.problem() {
            return Err(serde::ser::Error::custom(problem));
        }
        let wire = match self {
            Self::Setup(setup) => TwoFactorResponseOut {
                setup: Some(setup),
                recovery_codes: None,
                status: None,
            },
            Self::RecoveryCodes(codes) => TwoFactorResponseOut {
                setup: None,
                recovery_codes: Some(codes),
                status: None,
            },
            Self::Disabled => TwoFactorResponseOut {
                setup: None,
                recovery_codes: None,
                status: Some(TwoFactorStatus::Disabled),
            },
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TwoFactorResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;

        let wire = TwoFactorResponseIn::deserialize(deserializer)?;
        let setup = not_null(wire.setup).map_err(D::Error::custom)?;
        let codes = not_null(wire.recovery_codes).map_err(D::Error::custom)?;
        let status = not_null(wire.status).map_err(D::Error::custom)?;
        let answer = match (setup, codes, status) {
            (Some(setup), None, None) => Self::Setup(setup),
            (None, Some(codes), None) => Self::RecoveryCodes(codes),
            (None, None, Some(TwoFactorStatus::Disabled)) => Self::Disabled,
            (None, None, Some(_)) => {
                return Err(D::Error::custom(
                    "a two-factor answer's `status` is only `disabled` (D76)",
                ));
            }
            _ => {
                return Err(D::Error::custom(
                    "a two-factor answer has exactly one of `setup`, `recoveryCodes` or `status` \
                     (D76)",
                ));
            }
        };
        match answer.problem() {
            Some(problem) => Err(D::Error::custom(problem)),
            None => Ok(answer),
        }
    }
}

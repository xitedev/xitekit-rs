//! Token secrets (D243 item 3): opaque, 256 bits from the operating system's CSPRNG, base64url,
//! prefixed for secret scanners, stored only as SHA-256.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// What a token is for; its secret starts with [`TokenKind::prefix`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TokenKind {
    /// A personal token the actor created in the profile (`xkmcp_pat_`).
    Personal,
    /// An OAuth access token (`xkmcp_at_`), at most 1 hour.
    Access,
    /// An OAuth refresh token (`xkmcp_rt_`), rotating.
    Refresh,
}

impl TokenKind {
    /// Every kind.
    pub const ALL: [Self; 3] = [Self::Personal, Self::Access, Self::Refresh];

    /// The fixed prefix of the kind's secrets.
    #[must_use]
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Personal => "xkmcp_pat_",
            Self::Access => "xkmcp_at_",
            Self::Refresh => "xkmcp_rt_",
        }
    }

    /// The kind whose prefix `secret` carries.
    #[must_use]
    pub fn of(secret: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| secret.starts_with(kind.prefix()))
    }
}

/// Random bytes in a secret.
pub const SECRET_BYTES: usize = 32;
/// Characters of the random part shown after the prefix (`profile.mcp`, D242).
pub const SHOWN_CHARS: usize = xitekit_core::auth::MAX_PREFIX_SECRET_CHARS;

/// A token secret. `Debug` shows only [`shown_prefix`](Self::shown_prefix); the secret leaves
/// only through [`expose`](Self::expose), once, in the answer that created or rotated it. It is
/// neither `Clone` nor comparable: a presented secret is looked up by its [`hash`].
pub struct Secret {
    kind: TokenKind,
    text: String,
}

impl Secret {
    /// A new secret of `kind`, or `None` when the operating system gives no random bytes.
    #[must_use]
    pub fn generate(kind: TokenKind) -> Option<Self> {
        let mut bytes = [0u8; SECRET_BYTES];
        getrandom::fill(&mut bytes).ok()?;
        Some(Self {
            kind,
            text: format!("{}{}", kind.prefix(), URL_SAFE_NO_PAD.encode(bytes)),
        })
    }

    /// The secret's kind.
    #[must_use]
    pub fn kind(&self) -> TokenKind {
        self.kind
    }

    /// The whole secret. Show it once; never log it, store it or put it in a URL.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.text
    }

    /// The prefix and the first [`SHOWN_CHARS`] characters of the random part: what a list of
    /// tokens shows.
    #[must_use]
    pub fn shown_prefix(&self) -> &str {
        &self.text[..self.kind.prefix().len() + SHOWN_CHARS]
    }

    /// The SHA-256 the store keeps, as lowercase hex.
    #[must_use]
    pub fn hash(&self) -> String {
        hash(&self.text)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({}…)", self.shown_prefix())
    }
}

/// 32 random bytes as 43 base64url characters, without a prefix: an authorization code, a
/// pending consent request id or a client secret. `None` when the operating system gives no
/// random bytes. Store only its [`hash`].
#[must_use]
pub fn random_text() -> Option<String> {
    let mut bytes = [0u8; SECRET_BYTES];
    getrandom::fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

/// The SHA-256 of a presented secret, as lowercase hex: look the token up by it. A presented
/// secret is never compared as text.
#[must_use]
pub fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether `secret` has the shape of a token of `kind`: its prefix and 43 base64url
/// characters. A presented value of another shape is refused before any lookup.
#[must_use]
pub fn is_shaped(secret: &str, kind: TokenKind) -> bool {
    secret.strip_prefix(kind.prefix()).is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_prefixed_random_and_hashed() {
        let one = Secret::generate(TokenKind::Personal).unwrap();
        let two = Secret::generate(TokenKind::Personal).unwrap();
        assert_ne!(one.expose(), two.expose());
        assert!(is_shaped(one.expose(), TokenKind::Personal));
        assert!(xitekit_core::auth::is_token_secret(one.expose()));
        assert!(xitekit_core::auth::is_token_prefix(one.shown_prefix()));
        assert!(one.expose().starts_with(one.shown_prefix()));
        assert_eq!(one.hash().len(), 64);
        assert_eq!(one.hash(), hash(one.expose()));
        assert!(!format!("{one:?}").contains(one.expose()));
        assert_eq!(TokenKind::of(one.expose()), Some(TokenKind::Personal));
        let access = Secret::generate(TokenKind::Access).unwrap();
        assert!(!is_shaped(access.expose(), TokenKind::Personal));
        assert_eq!(TokenKind::of("mcp-abc"), None);
    }
}

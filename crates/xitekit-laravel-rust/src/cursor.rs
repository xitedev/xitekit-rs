//! The lifetime of sealed cursors (D161): an activity cursor (D99) and a palette cursor (D148)
//! carry their issue time under the MAC and stop opening once [`CursorLifetime`] has passed.

use std::time::Duration;

use crate::parent::{open_with, seal_with};

/// The lifetime of a sealed cursor from its issue (D161 item 1): 1 minute to 24 hours,
/// [`DEFAULT_CURSOR_MINUTES`] by default. An expired cursor is answered like a forged one: the
/// end of an activity list, an empty palette page. Within its lifetime a cursor may be used
/// again; its age runs from the answer that issued it, not from the sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorLifetime(Duration);

/// The default [`CursorLifetime`], in minutes.
pub const DEFAULT_CURSOR_MINUTES: u32 = 60;

/// How far in the future a cursor's issue time may be and still open: the clocks of two
/// servers behind one load balancer may differ that much. The MAC keeps a client from moving
/// the time.
pub const CLOCK_SKEW_SECONDS: i64 = 30;

/// The longest [`CursorLifetime`] D161 allows, in minutes.
pub const MAX_CURSOR_MINUTES: u32 = 24 * 60;

impl CursorLifetime {
    /// A lifetime of `minutes`.
    ///
    /// # Panics
    ///
    /// When `minutes` is 0 or over [`MAX_CURSOR_MINUTES`] (D161: at most 24 hours).
    #[must_use]
    pub const fn minutes(minutes: u32) -> Self {
        assert!(
            minutes >= 1 && minutes <= MAX_CURSOR_MINUTES,
            "CursorLifetime: 1 to 1440 minutes (D161)"
        );
        Self(Duration::from_secs(minutes as u64 * 60))
    }

    /// The lifetime as a duration.
    #[must_use]
    pub const fn duration(self) -> Duration {
        self.0
    }

    /// `plaintext` sealed ([`seal_with`]) after its issue time, `now` in Unix seconds.
    pub(crate) fn seal(
        key: &[u8; 32],
        aad: &[u8],
        plaintext: &[u8],
        now: i64,
    ) -> laravel::Result<String> {
        let mut timed = now.to_be_bytes().to_vec();
        timed.extend_from_slice(plaintext);
        seal_with(key, aad, &timed)
    }

    /// The plaintext of `sealed` ([`Self::seal`]) when it opens and was issued less than this
    /// lifetime before `now` (up to [`CLOCK_SKEW_SECONDS`] after it, for servers whose clocks
    /// differ a little); `None` for an expired one, one from further in the future and one that
    /// does not open. Every value runs one decryption.
    pub(crate) fn open(
        self,
        key: &[u8; 32],
        aad: &[u8],
        sealed: &str,
        well_formed: bool,
        now: i64,
    ) -> Option<Vec<u8>> {
        let opened = open_with(key, aad, sealed, well_formed)?;
        let (issued, plaintext) = opened.split_first_chunk::<8>()?;
        let age = now.checked_sub(i64::from_be_bytes(*issued))?;
        let lifetime = i64::try_from(self.0.as_secs()).unwrap_or(i64::MAX);
        (-CLOCK_SKEW_SECONDS..lifetime)
            .contains(&age)
            .then(|| plaintext.to_vec())
    }
}

impl Default for CursorLifetime {
    fn default() -> Self {
        Self::minutes(DEFAULT_CURSOR_MINUTES)
    }
}

/// Unix seconds now, as the framework's clock gives them (tests may travel).
pub(crate) fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [3; 32];

    #[test]
    fn a_cursor_opens_within_its_lifetime_only_d161() {
        let lifetime = CursorLifetime::minutes(30);
        let sealed = CursorLifetime::seal(&KEY, b"aad", b"after", 1_000).expect("sealed");
        for now in [1_000, 1_000 + 29 * 60, 1_000 + 30 * 60 - 1] {
            assert_eq!(
                lifetime.open(&KEY, b"aad", &sealed, true, now).as_deref(),
                Some(&b"after"[..]),
                "at {now}"
            );
        }
        assert!(
            lifetime
                .open(&KEY, b"aad", &sealed, true, 1_000 - 30)
                .is_some()
        );
        for now in [1_000 + 30 * 60, 1_000 + 31 * 60, 1_000 - 31] {
            assert_eq!(
                lifetime.open(&KEY, b"aad", &sealed, true, now),
                None,
                "at {now}"
            );
        }
        assert_eq!(lifetime.open(&KEY, b"other", &sealed, true, 1_000), None);
    }

    #[test]
    #[should_panic(expected = "1 to 1440 minutes")]
    fn a_lifetime_over_a_day_is_refused_d161() {
        let _ = CursorLifetime::minutes(1441);
    }

    #[test]
    #[should_panic(expected = "1 to 1440 minutes")]
    fn a_zero_lifetime_is_refused_d161() {
        let _ = CursorLifetime::minutes(0);
    }
}

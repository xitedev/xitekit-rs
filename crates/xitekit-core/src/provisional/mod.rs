//! **Provisional** modules mirroring spec changes that are proposed but not released.
//!
//! Nothing here is validated against the vendored schemas (spec `0.2.0-alpha.0`), and the
//! shapes may change when the spec lands. Each module sits behind its own Cargo feature,
//! off by default.

#[cfg(feature = "provisional-dashboard")]
pub mod dashboard;

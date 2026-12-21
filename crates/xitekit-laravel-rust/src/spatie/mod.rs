//! Bridges to spatie's Rust packages (`docs/spatie-packages.md`), one Cargo feature each.

#[cfg(feature = "spatie-permission")]
pub mod permission;

#[cfg(feature = "spatie-media")]
pub mod media;

#[cfg(feature = "spatie-translatable")]
pub mod translatable;

#[cfg(feature = "spatie-tags")]
pub mod tags;

#[cfg(feature = "spatie-activitylog")]
pub mod activitylog;

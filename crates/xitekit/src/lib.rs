#![doc = include_str!("../README.md")]
//!
//! ```
//! // `xitekit::X` is `xitekit_core::X`.
//! assert_eq!(xitekit::SPEC_VERSION, xitekit_core::SPEC_VERSION);
//! ```
//!
//! ```
//! // With the `laravel-rust` feature, `xitekit::laravel_rust` is `xitekit_laravel_rust`.
//! #[cfg(feature = "laravel-rust")]
//! use xitekit::laravel_rust::render;
//! ```

pub use xitekit_core::*;

/// The laravel-rust adapter, `xitekit_laravel_rust` (feature `laravel-rust`). A module of its
/// own rather than a glob: the core and the adapter both have `error_page`, `options`,
/// `palette`, `scope`, `search`, `two_factor` and `upload`.
#[cfg(feature = "laravel-rust")]
pub use xitekit_laravel_rust as laravel_rust;

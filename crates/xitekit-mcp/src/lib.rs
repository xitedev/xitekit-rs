//! The framework-free core of a xitekit MCP server (D241 to D243 of xitekit-spec).
//!
//! An application exposes its own MCP server so that AI agents call its tools for a signed-in
//! actor. This crate holds what does not depend on a web framework:
//!
//! - [`level`]: the levels `mcp:read` ⊂ `mcp:write` ⊂ `mcp:full`, scope strings and the
//!   effective level of a call (D243 items 1 and 2);
//! - [`secret`]: opaque, prefixed token secrets of 256 bits and their SHA-256 (D243 item 3);
//! - [`tool`] and [`registry`]: tools with typed arguments, their kinds and permissions, the
//!   write guards (dry run, idempotency key, confirmation, single-use confirm tokens), and the
//!   decision for a call: run, step up (`403 insufficient_scope`) or unknown (D243 items 2
//!   and 9);
//! - [`redact`]: arguments as the audit log keeps them (D243 item 10);
//! - [`error`]: the stable error codes of a tool call;
//! - [`oauth`]: the framework-free part of the OAuth authorization server (D243 items 4, 5).
//!
//! Storage (idempotency, spent confirm tokens), encryption and the clock come from the
//! application's framework through [`tool::Guards`]; the `xitekit-laravel-rust` feature `mcp`
//! will implement it on laravel-rust (RS-151).

#![cfg_attr(test, recursion_limit = "256")]
// `ToolError` is the answer an agent reads, on a cold path; boxing it would only make every
// tool harder to write.
#![allow(clippy::result_large_err)]

pub mod error;
pub mod level;
pub mod oauth;
pub mod redact;
pub mod registry;
pub mod secret;
pub mod tool;

pub use error::{ToolError, ToolErrorCode};
pub use level::{McpLevel, McpMaxLevel, effective_level, level_from_scopes, scope_of};
pub use registry::{Caller, Decision, Refusal, Registry, RegistryError};
pub use secret::{Secret, TokenKind};
pub use tool::{
    Annotations, ConfirmClaims, Guards, Mode, NoArgs, Principal, PrincipalKind, Ran, Reserved,
    Settle, Tool, ToolKind,
};

/// A boxed future, as tools and [`Guards`] return them.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

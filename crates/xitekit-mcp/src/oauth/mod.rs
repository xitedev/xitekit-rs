//! The framework-free part of the MCP authorization server (D243 items 4 and 5; brief §5):
//! OAuth 2.1 with PKCE `S256`, client ID metadata documents, resource indicators and `iss`.
//!
//! - [`params`]: query and form parameters, each at most once;
//! - [`uri`]: canonical resources, redirect URI rules and matching, CIMD URLs;
//! - [`ip`]: which addresses a CIMD fetch may connect to;
//! - [`pkce`]: `S256` challenges;
//! - [`authorize`]: the two-stage check of an authorization request and its redirects;
//! - [`cimd`]: checking a fetched client metadata document;
//! - [`token`]: client credentials, token and revocation requests, the token answer;
//! - [`metadata`]: the discovery documents;
//! - [`error`]: OAuth error codes and bodies.
//!
//! Storage, sessions, the fetch and the consent page belong to the adapter.

pub mod authorize;
pub mod cimd;
pub mod error;
pub mod ip;
pub mod metadata;
pub mod params;
pub mod pkce;
pub mod token;
pub mod uri;

pub use error::{OAuthError, OAuthErrorCode};
pub use params::Params;

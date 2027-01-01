# xitekit-laravel-rust

Glue between the [xitekit](https://github.com/xitedev/xitekit-spec) contract
(`xitekit-core`) and [laravel-rust](https://github.com/laravel/rust-framework) 0.7: renders
xitekit pages as Inertia responses, reads the protocol requests through scopes, and ships the
security middleware (`SecurityHeaders`, `DocumentHead`, `RequireXitekitHeader`), uploads,
media and signed media URLs, two-factor and phone sign-in flows, an MCP server with personal
tokens (feature `mcp`), and test helpers (feature `testing`, with the spec's access-case
runner).

Version 1.9, conforming to xitekit-spec 1.13. The full API and the setup for an application are
in the [xitekit-rs docs](https://github.com/xitedev/xitekit-rs/blob/main/docs/README.md) and
[docs/agents/building-apps.md](https://github.com/xitedev/xitekit-rs/blob/main/docs/agents/building-apps.md).

MIT licensed (`LICENSE`).

# Changelog

## [Unreleased]

### Added

- Spec pin: `spec.lock` (xitekit-spec 0.2.0-alpha.0), `vendor/xitekit-spec/` (schema, fixtures,
  `SPEC_VERSION`), `scripts/sync-spec.sh` and `scripts/check-spec.sh`.
- `xitekit-core`: serde types and builders for forms (text, textarea, boolean, select,
  checkbox, radio fields), auth presets (login, forgot/reset password, profile, profile
  password), tables and table data, commands, menu, layout, shared props (incl. toasts),
  error bodies, money (`rust_decimal`) and phone values.
- Permission gating: `.can(..)`, `.visible_if(..)`, `.disabled_unless(..)`, resolved
  server-side with `authorize`; unresolved permissions fail serialization.
- `provisional-dashboard` feature: `xitekit_core::provisional::dashboard`, mirroring the
  dashboard kind proposed for spec 0.3.0-alpha.0. Not covered by the pinned spec.
- `xitekit-laravel-rust`: `render` through laravel-rust's Inertia middleware, `share` for the
  `xk` prop, `forbidden` / `not_found` / `invalid` errors, `FormValues` middleware.
- `examples/demo`: session-guard login (rate limited), logout, forgot/reset, profile pages, a
  policy-gated table page and row action; synthetic users.
- Tests: builders validated against the vendored schemas (`jsonschema`), fixture roundtrips,
  invalid fixtures rejected; a deferred-fixture list.
- CI: fmt, clippy, test, MSRV 1.99, cargo-deny (licenses), check-spec, scrub.
- Docs: `docs/laravel-rust-gaps.md`.

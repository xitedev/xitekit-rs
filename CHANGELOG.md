# Changelog

## [Unreleased]

### Added

- Spec pin: `spec.lock` (xitekit-spec 0.3.0-alpha.0, head of spec PR #3 before merge; first
  pinned at 0.2.0-alpha.0), `vendor/xitekit-spec/` (schema, fixtures, `SPEC_VERSION`),
  `scripts/sync-spec.sh` and `scripts/check-spec.sh`.
- `xitekit-core`: serde types and builders for forms (text, textarea, boolean, select,
  checkbox, radio fields), auth presets (login, forgot/reset password, profile, profile
  password), tables and table data, commands, menu, layout, shared props (incl. toasts),
  error bodies, money (`rust_decimal`) and phone values.
- Permission gating: `.can(..)`, `.visible_if(..)`, `.disabled_unless(..)`, resolved
  server-side with `authorize`; unresolved permissions fail serialization.
- Dashboards (`kind: dashboard`): stat widgets (safe integer, decimal string or money values;
  deltas with direction, tone and unit) and table widgets (embedded or lazy under `/_xk/`),
  gated per widget; unique widget and table ids enforced.
- `auth` layout: `Page::layout`, `SharedProps::for_page`, and `render` in
  `xitekit-laravel-rust` force it for `auth.*` presets.
- Safe-integer numbers on the wire (`xitekit_core::number`).
- `provisional-auth-links` feature: `links` on auth forms (not in the spec yet).
- `xitekit-laravel-rust`: `render` through laravel-rust's Inertia middleware, `share` for the
  `xk` prop, `forbidden` / `not_found` / `invalid` errors, `FormValues` middleware.
- `examples/demo`: session-guard login (rate limited), logout, forgot/reset, profile pages, a
  dashboard with stat cards and table widgets, a policy-gated table page and row action;
  synthetic users.
- Tests: builders validated against the vendored schemas (`jsonschema`), fixture roundtrips,
  invalid fixtures rejected; a deferred-fixture list.
- CI: fmt, clippy, test, MSRV 1.99, cargo-deny (licenses), check-spec, scrub.
- Docs: `docs/laravel-rust-gaps.md`.

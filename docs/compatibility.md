# Compatibility

Which versions of xitekit-spec, laravel-rust and Rust each release of these crates works with. The renderer's own table: xitekit-vue `docs/compatibility.md`.

- Spec: [xitekit-spec](https://github.com/xitedev/xitekit-spec) `1.5.0`, pinned in
  [`spec.lock`](../spec.lock) to commit `8e54b0c` on the spec's `main` (decisions D35–D243).
  Refresh with `scripts/sync-spec.sh` and check with `scripts/check-spec.sh`.
- MSRV: Rust **1.99** (edition 2024), the same as laravel-rust 0.3.

## Spec versions

| xitekit-rs | Spec | Conforms to |
|------------|------|-------------|
| `1.0.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.1.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.2.0` | `1.1.0` | spec 1.1 (every required case of the 1.1 fixtures, D168–D171) |
| `1.3.0` | `1.2.0` | spec 1.2 (every required case of the 1.2 fixtures, D172) |
| `1.4.0` | `1.3.0` | spec 1.3 (every required case of the 1.3 fixtures, D173–D184, and the optional `access/login-throttle`) |
| `1.5.0` | `1.4.0` | spec 1.4 (every required case of the 1.4 fixtures, D185–D240, and the optional `access/login-throttle`) |
| `1.6.1` | `1.5.0` | spec 1.5 (as 1.6.0; a PageForm fix) |
| `1.6.0` | `1.5.0` | spec 1.5 (every required case of the 1.5 fixtures, D241–D243 and `access/column-hidden-stack-child`, and the optional `access/login-throttle`) |

This table lists each xitekit-rs version against the spec 1.x minor it conforms to: a version
conforms to 1.N when the demo passes every required case of the 1.N fixtures with `since` at
most 1.N (D116; the spec's `docs/versioning.md`: a minor may grow a required case).

## Compatibility of later minors (D115)

Renderers ignore object keys they do not know (outside commands), but this crate stays a strict
producer and reader: every wire type refuses unknown keys, and a server sends a new key, widget
type or command option only once every renderer it serves is pinned on a spec version that
knows it. `crates/xitekit-core/tests/consumer_d115.rs` checks the spec's consumer fixtures: the
types refuse each payload as it is and read it with the added keys removed. Case runners expose
`since` (D116) through `AuthCase::since` / `ResourceCase::since`.

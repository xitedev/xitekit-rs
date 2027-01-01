# Compatibility

Which versions of xitekit-spec, laravel-rust and Rust each release of these crates works with. The renderer's own table: xitekit-vue `docs/compatibility.md`.

- Spec: [xitekit-spec](https://github.com/xitedev/xitekit-spec) `1.13.0`, pinned in
  [`spec.lock`](../spec.lock) to commit `58d3733` (tag `v1.13.0`, decisions D35–D256).
  Refresh with `scripts/sync-spec.sh` and check with `scripts/check-spec.sh`.
- MSRV: Rust **1.99** (edition 2024), the same as laravel-rust 0.7.

## Spec versions

| xitekit-rs | Spec | Conforms to |
|------------|------|-------------|
| `1.0.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.1.0` | `1.0.0` | spec 1.0 (every required case, all `since: "1.0.0"`) |
| `1.2.0` | `1.1.0` | spec 1.1 (every required case of the 1.1 fixtures, D168–D171) |
| `1.3.0` | `1.2.0` | spec 1.2 (every required case of the 1.2 fixtures, D172) |
| `1.4.0` | `1.3.0` | spec 1.3 (every required case of the 1.3 fixtures, D173–D184, and the optional `access/login-throttle`) |
| `1.5.0` | `1.4.0` | spec 1.4 (every required case of the 1.4 fixtures, D185–D240, and the optional `access/login-throttle`) |
| `1.6.0` | `1.5.0` | spec 1.5 (every required case of the 1.5 fixtures, D241–D243 and `access/column-hidden-stack-child`, and the optional `access/login-throttle`) |
| `1.6.1` | `1.5.0` | spec 1.5 (as 1.6.0; a PageForm fix) |
| `1.6.2` | `1.6.0` | spec 1.6 (every required case of the 1.6 fixtures, D244 sessionSettings and sessionStatus, and the optional `access/login-throttle`) |
| `1.6.3` | `1.6.0` | spec 1.6 (as 1.6.2; a MediaField rollback fix) |
| `1.7.0` | `1.6.0` | spec 1.6 (as 1.6.3; laravel-rust 0.4) |
| `1.7.1` | `1.7.0` | spec 1.7 (every required case of the 1.7 fixtures, D245 table export, D246 saved views, D247 ordering and accent folding, and the optional `access/login-throttle`) |
| `1.7.2` | `1.9.0` | not published (the release check failed on the facade); see 1.7.3 |
| `1.7.3` | `1.9.0` | spec 1.9 (every required case of the 1.9 fixtures, D248 development MCP server, D249 change log and `access/change-log`, and the optional `access/login-throttle`; the facade gains `database-*` driver features) |
| `1.8.0` | `1.9.0` | spec 1.9 (as 1.7.3; laravel-rust 0.5) |
| `1.8.1` | `1.9.0` | spec 1.9 (as 1.8.0; server texts in the request's language) |
| `1.8.2` | `1.9.0` | spec 1.9 (as 1.8.1; runtime media disks, named activity logs; own change-log events and the `log` filter go beyond D249) |
| `1.8.3` | `1.10.0` | spec 1.10 (D250: own events, notes and named logs; names outside `ownEvent` are refused; MCP client documents may list other grant types) |
| `1.9.0` | `1.10.0` (main `52af8cf`) | spec 1.10 (as 1.8.3, plus D251 command icons and D252 date locale from spec main; laravel-rust 0.7) |
| `1.9.1` | `1.12.0` | spec 1.12 (as 1.9.0, plus D253 password confirmation; no new required case) |
| `1.9.2` | `1.12.0` | spec 1.12 (as 1.9.1; Ukrainian lines for the D253 messages) |
| `1.9.3` | `1.13.0` | spec 1.13 (as 1.9.2, plus D254 active sign-ins, D255 remembered browsers and D256 confirmation of a new browser; no new required case) |

This table lists each xitekit-rs version against the spec 1.x minor it conforms to: a version
conforms to 1.N when the demo passes every required case of the 1.N fixtures with `since` at
most 1.N (D116; the spec's `docs/versioning.md`: a minor may grow a required case).

## laravel-rust versions

| xitekit-rs | laravel-rust |
|------------|--------------|
| `1.0.0` | `0.2` |
| `1.1.0` to `1.6.3` | `0.3` |
| `1.7.0`, `1.7.1`, `1.7.2`, `1.7.3` | `0.4` |
| `1.8.0`, `1.8.1`, `1.8.2`, `1.8.3` | `0.5` |
| `1.9.0`, `1.9.1`, `1.9.2`, `1.9.3` | `0.7` |

## Version policy

- The minor (second number) of xitekit-rs follows the minor of laravel-rust: 1.0 goes with
  laravel-rust 0.2, 1.1 with 0.3, 1.7 with 0.4, 1.8 with 0.5, 1.9 with 0.7 (0.6 was skipped).
- 1.2.0 to 1.6.1 were released on laravel-rust 0.3 by mistake. The owner kept them as they are
  (2026-12-13); released versions are never renumbered.
- A change of xitekit-rs alone, without a new laravel-rust minor, bumps the patch (third
  number). The release on laravel-rust 0.4 was 1.7.0 (XIT-553), the one on 0.5 was 1.8.0 (XIT-579), the one on 0.7 is 1.9.0 (XIT-595); spec 1.7.0 (D245–D247) ships
  in 1.7.1 (XIT-556), a patch by this rule although it adds API; specs 1.8.0 and 1.9.0
  (D248, D249) ship in 1.7.2 (XIT-576), likewise.
- `@xitedev/xitekit` (xitekit-vue) and xitekit-php version by compatibility with the spec, not
  by laravel-rust.
- laravel-rust is at 0.7.0 now (the latest on crates.io; 0.6.0 and 0.7.0 were both published 2026-12-26).

## xitekit packages by spec version

As of 2027-01-01. Sources: this table, xitekit-vue `docs/compatibility.md`, xitekit-php
`spec.lock`.

| Spec | xitekit-rs | `@xitedev/xitekit` (vue) | xitekit-php |
|------|------------|--------------------------|-------------|
| `1.0.0` | `1.0.0`, `1.1.0` | `1.0.0`, `1.0.1` | — |
| `1.1.0` | `1.2.0` | `1.1.0`, `1.2.2` | — |
| `1.2.0` | `1.3.0` | — | — |
| `1.3.0` | `1.4.0` | — | — |
| `1.4.0` | `1.5.0` | `1.3.0` | — |
| `1.5.0` | `1.6.0`, `1.6.1` | `1.4.0` | — |
| `1.6.0` | `1.6.2`, `1.6.3`, `1.7.0` | `1.5.0` | `1.0.0`, `1.0.1` |
| `1.7.0` | `1.7.1` | `1.6.0` | `1.1.0`, `1.2.0` |
| `1.8.0` | — | — | — |
| `1.9.0` | `1.7.3`, `1.8.0`, `1.8.1`, `1.8.2` | `1.7.0` | `1.3.0` |
| `1.10.0` | `1.8.3`, `1.9.0` | `1.8.0` | — |
| `1.11.0` | — | — | `1.4.0` |
| `1.12.0` | `1.9.1`, `1.9.2` | `1.9.0` | — |
| `1.13.0` | `1.9.3` | `1.10.0` | — |

## Compatibility of later minors (D115)

Renderers ignore object keys they do not know (outside commands), but this crate stays a strict
producer and reader: every wire type refuses unknown keys, and a server sends a new key, widget
type or command option only once every renderer it serves is pinned on a spec version that
knows it. `crates/xitekit-core/tests/consumer_d115.rs` checks the spec's consumer fixtures: the
types refuse each payload as it is and read it with the added keys removed. Case runners expose
`since` (D116) through `AuthCase::since` / `ResourceCase::since`.

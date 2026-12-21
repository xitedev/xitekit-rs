# xitekit

The Rust side of [xitekit](https://github.com/xitedev/xitekit-spec), a server-driven admin and
cabinet UI toolkit, in one crate. This is a facade: it re-exports
[`xitekit-core`](https://crates.io/crates/xitekit-core) (the contract's serde types and
builders) and, with the `laravel-rust` feature,
[`xitekit-laravel-rust`](https://crates.io/crates/xitekit-laravel-rust) (rendering on
laravel-rust). It has no code of its own and carries the same version as both.

```sh
cargo add xitekit                          # the contract types only
cargo add xitekit --features laravel-rust,database-sqlite  # plus the laravel-rust adapter and a driver
```

| Feature | Enables |
|---|---|
| `laravel-rust` | the adapter as `xitekit::laravel_rust`, with `typed` (which needs a laravel-rust database driver) |
| `database-sqlite`, `database-postgres`, `database-mysql` | `laravel-rust` and that laravel-rust driver (none is a default) |

`laravel-rust` alone does not compile until a driver is on: pick one of the `database-*`
features, or enable a driver on `laravel-rust` yourself. `--all-features` (docs.rs) enables all three.

| In this crate | Is |
|---|---|
| `xitekit::X` | `xitekit_core::X` |
| `xitekit::laravel_rust` (feature `laravel-rust`) | `xitekit_laravel_rust` |

Adapter features such as `testing`, `model-options` or the spatie bridges are enabled on
`xitekit-laravel-rust` itself (add it next to this crate with the same version). Available
from 1.1.0. The API, the pinned spec version and the security model are documented in the
[xitekit-rs docs](https://github.com/xitedev/xitekit-rs/blob/main/docs/README.md).

MIT licensed (`LICENSE`).

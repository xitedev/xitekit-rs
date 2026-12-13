# How to add a field type

A new field type is a contract change first. The order across the three repositories is
fixed: spec, then this repository, then the renderer. Never add a type here that the pinned
spec does not have.

## 1. Spec (xitekit-spec, its own task)

Schema (`schema/field.schema.json`, the value shape in `form.schema.json` where values are
typed), valid and invalid fixtures, i18n keys in every locale the spec ships, generated
`types/`, a `check:gates` negative test for every new checker, `CHANGELOG.md` and a decision
in xitekit-spec `docs/decisions.md`. Wait for it to merge.

## 2. This repository

1. Repin: `scripts/sync-spec.sh --from ../xitekit-spec` after writing the new `version`,
   `commit` and `schemaSha256` into `spec.lock` (`docs/agents/commands.md`), then
   `scripts/check-spec.sh`.
2. Type: add the variant to `FieldType` (`wire_enum!` in `crates/xitekit-core/src/field.rs`),
   with the wire name of the schema.
3. Builder: a constructor `Field::<type>(name, ..)` next to the others, and the options the
   schema allows as `#[must_use]` setters. Wire structs are closed (`deny_unknown_fields`
   or hand-written serde that refuses unknown keys), so a new key needs a field, not a
   `serde_json::Value` bag.
4. Checks: everything JSON Schema cannot express goes in `Field::problem` (or the form-level
   check in `crates/xitekit-core/src/form.rs`), so serialization fails closed. Cover values:
   `Field::empty_value`, translatable values (`crates/xitekit-core/src/translatable.rs`),
   secret-looking names and masks (D113), `dependsOn` targets (D112), and unique names (D28).
5. Adapter: only if the type has an endpoint (uploads, options, generators). Every endpoint
   reaches records through a `Scope` and re-checks the actor (`docs/agents/building-apps.md`).
6. Golden tests: `crates/xitekit-core/tests/fixtures.rs` round-trips every valid fixture and
   rejects every invalid one. A new fixture the types cannot cover yet goes in `DEFERRED` with
   a reason; an invalid fixture only code can reject goes in `SCHEMA_CANNOT_REJECT` and needs
   a test that the type rejects it.
7. Behaviour tests in `crates/xitekit-core/tests/` (one file per decision, such as
   `phone_d114.rs`), including denial and fail-closed cases.
8. Docs: "Field types" in `docs/guide/forms.md`, `CHANGELOG.md` (Added, or Breaking with the migration), the
   task row in `docs/backlog.md`, a row in `docs/agents/contract-map.md`.

## Every new type

- Re-export new public types in the `pub use` lists of `crates/xitekit-core/src/lib.rs`.
- A repin with new decisions needs their rows in `docs/agents/contract-map.md`
  (`scripts/check-agents.sh` fails until then).
- Show the type in the demo (`examples/demo/src/pages.rs`, `protocol.rs` for endpoints) when
  it has server behaviour, with a feature test in `examples/demo/src/tests.rs`.
- New variants of a public `#[non_exhaustive]` enum are "Added" in `CHANGELOG.md`; a stricter
  check on something that serialized before is "Breaking" with what to change.

## 3. Renderer (xitekit-vue, its own task)

Component, registry entry, unit tests and e2e, after its own repin.

## Traps

- `localHref` / `navHref` for every URL; a raw string link fails the contract.
- Masked values come from `Mask::apply` / `Mask::cell`, never a hand-written string.
- A password, masked, `sensitive` or secret-looking field is never a `dependsOn` target.
- Field names are unique in a form, including stack children and command parameter fields.
- Groups and repeaters (D121) take only the field types of their allowlist, checked in
  `crates/xitekit-core/src/nested.rs`: the spec decides whether the new type may be a child;
  cover the answer in `crates/xitekit-core/tests/nested_d121.rs` either way.
- An endpoint answer that carries a grant (an upload token, a handle, a generated secret) is
  exactly `Cache-Control: no-store` and has a spec access case under
  `vendor/xitekit-spec/fixtures/access/` replayed by the demo.

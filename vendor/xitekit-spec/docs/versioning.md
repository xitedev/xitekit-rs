# Spec versioning

The file `SPEC_VERSION` is the source of truth for the contract version. It uses [Semantic Versioning 2.0.0](https://semver.org/). This repository is not published as a language package; backends and the Vue renderer pin the spec version themselves (for example via `spec.lock`).

Every release from `1.0.0` on gets an annotated tag `v<major>.<minor>.<patch>` on its release commit, pushed by the owner before `SPEC_VERSION` moves on. GitHub Pages publishes the schemas of every such tag at their `$id` (`docs/ci.md`), so a missing tag makes that version's `$id` URLs disappear at the next Pages run. Pre-releases are not tagged.

This document is the versioning source of truth. For the 0.x line it **replaces** the “major = breaking” sentence in `docs/02-schema-contract.md` §8.17. After 1.0.0 the two agree: a breaking schema change is a major bump.

## What counts as a change

| Kind | Examples | Semver (1.0.0 and later) | Semver (before 1.0.0, on the pre-release triple; D118: no 0.x release) |
| --- | --- | --- | --- |
| Patch | Fixture or schema wording that does not change validation or byte-for-byte JSON; documentation-only fixes | `x.y.Z` | `0.y.Z` |
| Minor | New optional keys, new optional schemas, new valid fixtures, backward-compatible `enum` additions (consumers ignore unknown keys outside commands; an unknown discriminator value, or an unknown field `inputType`, `mode` or `submit.method`, shows a placeholder, is left out or fails closed, an unknown presentational enum value counts as absent, D115 items 1 and 2; behaviour-changing additions reach only renderers pinned on a version that knows them, D115 item 4); a required case or behaviour change for a rule already in `docs/security.md` or a decision, with `### Behaviour to adopt` (D116); a CLDR, ICU, libphonenumber or ISO 4217 update that changes display strings only, or widens validity with a `### Data` section (D117) | `x.Y.0` | `0.Y.0` |
| Breaking | Removed or renamed keys, changed types, newly required keys, tightened validation that rejects previously valid JSON, fixture expectation changes that implementations must follow, a rule that narrows what is shown and relies on renderers reading a new key (D115 item 3), a required case that adds a new requirement (D116), a data update that narrows or changes validity (minor units, a removed number range), unless the owner accepts it as a correction of the standard (D117) | `X.0.0` | **minor bump** (`0.Y.0`) **and** a breaking mark in `CHANGELOG.md` |

A breaking schema change is always a major bump once the spec is at 1.0.0 or later. Before 1.0.0, the same change is a minor bump plus an explicit mark in `CHANGELOG.md` (a `### Breaking` section, or a `**BREAKING**` prefix on the entry). That mark is mandatory: a pre-1.0 minor bump without it is incomplete.

## Pre-release history (closed at 1.0.0)

While `SPEC_VERSION` carried a pre-release label (the last was `0.8.0-alpha.24`; `1.0.0` is the first release without one), these rules applied:

- Patch stays on the same triple: `0.1.0-alpha.(N+1)`.
- Backward-compatible additions may stay on that patch sequence, or start a new minor pre-release (`0.2.0-alpha.0`) if a new triple is wanted.
- Breaking bumps the 0.x minor and resets the pre-release, e.g. `0.2.0-alpha.0`, plus the breaking mark in `CHANGELOG.md`.
- Dropping the suffix is its own release. It is not implied by a breaking change. D118: there is no 0.x, beta or rc release; the first version without a suffix is `1.0.0`.

Pre-release labels do not replace the patch / minor / breaking decision. They only say how that decision is written onto the current triple.

### Behaviour to adopt

An owner decision may change what implementations do without changing any JSON shape: a server answers with another status, applies a default, reports a parameter in `meta.ignored`, or a renderer sends another request. Such a change:

- rejects no previously valid JSON, and changes neither the verdict nor the expected output of any existing fixture;
- may add required access cases and `check:cases` rules that an implementation must change its code to pass;
- is listed in `CHANGELOG.md` under `### Behaviour to adopt`, one line per decision, naming the behaviour (and, where known, the implementations) that changes.

Before the first release without a suffix it may stay on the patch sequence of the current triple (`0.3.0-alpha.2` did). From 1.0.0 on (D116):

- every SEC case known before 1.0 lands before the `1.0.0` tag, so 1.x carries no known security debt in this category;
- a new required case or a behaviour change that checks a rule already in `docs/security.md` or an existing decision is a **minor** (`x.Y.0`) with a `### Behaviour to adopt` section, never a patch;
- a required case that adds a **new requirement**, one not in `docs/security.md` or any decision before, is **breaking** (a major), because it fails backends that conformed before;
- every required access case carries `since`, the spec version that first required it (`1.0.0` for the 1.0 baseline; `check:cases` fails without it from 1.0.0 on and warns before). A backend claims "conforms to 1.N" when it passes every required case whose `since` is at most 1.N, in the fixtures of 1.N (the version it pins). A later minor may grow a required case with steps for a rule already written; the case keeps its `since`, and the new steps count from that minor on, because they are not in the fixtures of the earlier one.

The patch expectation "a patch must not require implementation code changes" below does not apply to a pre-release behaviour change. A behaviour change or required case for an existing rule is not Breaking, because no JSON validity and no existing fixture expectation changes; one that adds a new requirement is (above).

D254 item 6 changes the password counter of D253 item 5 without a new requirement: a backend that still counts failed passwords per actor alone conforms.

## Publishing (D118)

Schemas are published at their `$id` URLs, which keep the exact version; a published version's files never change. Packages keep their own semver and map it to a spec 1.x minor in their README.

## Changelog

Every pull request that changes the contract (schema, fixtures, canonical JSON rules, or `SPEC_VERSION`) must update `CHANGELOG.md`. Follow [Keep a Changelog](https://keepachangelog.com/).

- Put new work under `[Unreleased]` while it is in flight.
- A data update (D117) gets a `### Data` section naming the data, the old and new versions and what changed.
- When `SPEC_VERSION` changes, move the matching entries under a heading `## [VERSION] - YYYY-MM-DD`.
- Breaking changes before 1.0.0 still appear under a minor version heading, with the breaking mark described above.

`npm run check:version` (part of `npm run check` and `npm run check:all`, run locally before every merge; CI runs only when started by hand, `docs/ci.md`) checks that `SPEC_VERSION` is semver, matches `package.json` `version`, appears as a `CHANGELOG.md` heading, and is present in each schema `$id`. A contract-path change against `main` without a `CHANGELOG.md` change fails the CI job; `npm run check:all` runs the same guard locally with `git diff --name-only origin/main...HEAD` (a path under `schema/`, `fixtures/`, `i18n/` or `types/`, or `SPEC_VERSION`, needs a `CHANGELOG.md` change).

## Compatibility expectations

Implementations (`xitekit-rs`, `xitekit-vue`, and later `xitekit-php`) consume this repository as data: JSON Schema 2020-12 and fixtures. Which validator library each language uses is not part of this contract.

- A patch must not require implementation code changes (except a pre-release "Behaviour to adopt" change, above). From 1.0.0 on a behaviour change is a minor at least (D116).
- A minor must remain valid for consumers of the previous version of the same major line (or, before 1.0.0, the previous minor unless the changelog marks a break). Consumers ignore keys they do not know, except on commands, which they drop (D115). A new discriminator value (a column, widget or block type, a mask kind) is a minor that older renderers show as unsupported, and a new field type makes older renderers refuse the form; both, and new command keys, go only to renderers pinned on a version that knows them (D115 item 4). Producers (servers, fixtures, `check:schema`) stay strict.
- A change that narrows what is shown and relies on renderers reading a new key is breaking (D115 item 3).
- A breaking change (major after 1.0.0; marked minor before 1.0.0) may require implementation updates and a new pin.

`docs/02-schema-contract.md` is a draft of the larger table/form protocol. It is not the versioned machine contract; `schema/` and `fixtures/` are.

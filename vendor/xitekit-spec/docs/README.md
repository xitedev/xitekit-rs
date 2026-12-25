# xitekit-spec docs

## Start

- [How xitekit works](overview.md): the three parts, a page on the wire, the calls after the first load, security and conformance in brief
- [Versioning](versioning.md): what a patch, a minor and a major may change, and when a backend conforms to 1.N

## The contract

- [Decisions](decisions.md): every numbered decision (D14 on) with its reasons, and the open questions
- [The Xitekit page, dashboards and the auth layout](dashboard.md): the page props, widgets, lazy loads
- [Detail pages](detail.md): one record, its sections and typed blocks
- [Columns](columns.md): column primitives and the presets they replace
- [Canonical JSON](canonical-json.md): byte-stable rules for fixtures and dictionaries
- [Protocol draft](02-schema-contract.md): the original draft (in Ukrainian); its section numbers are cited by the schemas, and the decisions win where they differ

## Security

- [Security model](security.md): what every backend and renderer must check, never send and never store; what is machine-checked (§9); the MCP server profile (§10)
- [Development MCP server](dev-mcp.md): the local, read-only MCP server for coding agents (D248)
- [Change log](change-log.md): the change log of records, its built-in page and who sees what (D249, D250)

## Conformance

- [Fixtures](fixtures.md): unit fixtures, access cases and vectors, and their layout
- [Case DSL](case-dsl.md): the DSL version, freeze rules and the runner profile a package must support
- [Case DSL reference](case-dsl-reference.md): every key (generated)
- [Checks](checks.md): what each check script of this repository verifies

## Maintaining

- [`../CONTRIBUTING.md`](../CONTRIBUTING.md): checks before a push, change and commit rules
- [CI](ci.md): the local `check:all` run, the manual workflow and the Pages release
- [Backlog](backlog.md): planned work as self-sufficient briefs

## History

- [1.0 readiness](v1-readiness.md): the record of the 1.0 gate (released 2026-12-08)
- [Proposals](proposals/): drafts that are not part of the contract

Coding agents: [`../AGENTS.md`](../AGENTS.md) and [`agents/`](agents/).

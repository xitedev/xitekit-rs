# How xitekit works

xitekit is a toolkit for server-driven admin and client-cabinet interfaces. The server builds every page as JSON; a renderer draws it. This repository is the contract between the two.

## The three parts

| Part | Repository | Role |
| --- | --- | --- |
| Contract | xitekit-spec (here) | JSON Schemas, fixtures, access cases, dictionaries and the decisions behind them. No runtime code. |
| Backend | [xitekit-rs](https://github.com/xitedev/xitekit-rs) | Builders for pages, tables, forms and menus, and the HTTP glue for Laravel for Rust. A PHP backend (xitekit-php) is deferred. |
| Renderer | [xitekit-vue](https://github.com/xitedev/xitekit-vue) | Vue 3, Inertia and Nuxt UI components that draw any page the contract allows. |

A backend and a renderer built on the same contract work together without knowing about each other: the fixtures check the payloads and the access cases, and the rules no fixture can check are listed as review items in [`security.md`](security.md). Each package pins a released spec version; within 1.x a newer minor only adds ([`versioning.md`](versioning.md)).

## A page on the wire

Every xitekit page is one Inertia page object with the component `Xitekit` (HTTP error pages use `XitekitError`, D127) and fixed props (D16, [`dashboard.md`](dashboard.md)):

- `schema`: the page itself, told apart by `kind`: `form`, `table`, `dashboard` or `detail` ([`detail.md`](detail.md)).
- `xk`: shared props for the whole app: locale and dictionaries, layout (`app`, `guest` or `auth`), menu, user, toasts.
- `errors`: the validation errors of the last submit, one message per key.
- `data`: the rows, on table pages only.

Sign-in, sign-up, password reset, two-factor and the profile are forms with a `preset` (`auth.login`, `auth.register`, `auth.twofactor`, `profile.edit`, `profile.mcp`, `profile.sessions` and others in `schema/form.schema.json`), so the renderer draws them without page code of the backend's own.

## Calls after the first load

- **Navigation and page forms** are Inertia visits. A failed save answers `303` back to the form, with the errors in the next visit and no password echoed (D20); a successful one redirects as the form says.
- **Table controls** (search, sort, filters, pages) are Inertia partial reloads of the same URL that ask only for `data` (D16, D33).
- **Everything else** is a plain-JSON call to an endpoint under `/_xk/` that carries `X-Xitekit: 1` (D24): lazy widgets, filter options, row and bulk commands, selection, reveal, reorder, uploads, the locale switch, notifications, the command palette search, and the consent and MCP pages (D241, D242).

An application can also expose an MCP server, so that AI agents act for a signed-in user; its consent page and the user's MCP access page are xitekit pages too (D241, D242), and the server follows the MCP security profile (D243).

[`02-schema-contract.md`](02-schema-contract.md) is the original protocol draft (in Ukrainian; its section numbers are cited across the schemas). Where it and a decision differ, [`decisions.md`](decisions.md) wins.

## Security in one paragraph

The UI may face untrusted end users, so the server decides everything on every request and the client only shows. What an actor may not see is absent from the payload, not hidden. Keys from the client are checked against the actor's scope, and anything the client hands back is an opaque handle bound to the actor and the session. Secrets never travel in props, URLs or storage. [`security.md`](security.md) holds the full model, including the MCP server profile (§10, D243), and marks what the fixtures check and what is review-only.

## How conformance is checked

- **Unit fixtures** (`fixtures/<schema>/valid|invalid/`): every payload a package builds or reads must pass or fail as the path says.
- **Access cases** (`fixtures/access/`): request sequences run against a real backend per actor (typically `admin`, `manager` and `readonly`), with the expected status, body and leaks per step ([`fixtures.md`](fixtures.md), [`case-dsl.md`](case-dsl.md)).
- **Vectors** (`fixtures/search/`, `money/`, `phone/`, `mask/` and others): codec and formatting rules with expected output.

A backend conforms to spec 1.N when it passes every required case whose `since` is at most 1.N. The checks this repository runs on itself: [`checks.md`](checks.md).

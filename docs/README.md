# xitekit-rs docs

## Guides

- [Installation](guide/installation.md): the crates, crates.io, the facade, git pins and setup steps ([consumer setup](consumer-setup.md) has the details)
- [A first application](guide/first-app.md): a page handler, shared props, middleware, root view, asset version, partial reloads
- [Forms](guide/forms.md): page form submits, field types, modal forms, groups, repeaters and wizards, child forms, numbers and money
- [Tables](guide/tables.md): filters and the table query, column types, reorder, selection, bulk actions and reveal, relation loading, external search
- [Options](guide/options.md): async filter options, model options, trees
- [Saves, commands and links](guide/commands.md)
- [Dashboards and detail pages](guide/dashboards-and-detail.md): detail blocks and stats, charts, list and progress widgets, widgets in the URL
- [App chrome](guide/app-chrome.md): breadcrumbs, menu activation and badges, document head, error pages, palette search, generators
- [Sign-in and accounts](guide/auth.md): preset fields, remember tokens, session cookies, phone accounts, two-factor
- [Files and media](guide/files-and-media.md): media endpoints, signed URLs, uploads
- [Change log](guide/change-log.md): opt a model in, the list and entry pages, record history (D249)
- [Testing](guide/testing.md)
- [Spatie bridges](spatie-packages.md): permission, media, translatable, tags
- [MCP server with OAuth](guide/mcp.md): adopting the MCP server in an application: tools, hooks, routes, consent and profile pages, custom profile pages, lifecycle, testing
- [MCP core crate](../crates/xitekit-mcp/README.md): the framework-free core (D241–D243)

## Reference

- [Security](security.md): permissions, masked values, secure defaults, headers and CORS, data scoping, every entry point and its guard
- [Compatibility](compatibility.md): spec, laravel-rust and Rust versions per release
- [Conformance](conformance.md): how the spec's access cases run against the crates
- [Not covered yet](limitations.md): what stays the application's
- [laravel-rust gaps](laravel-rust-gaps.md): where laravel-rust and the contract differ
- [Scope and non-goals](scope.md): what belongs in xitekit and what stays in a product
- [Demo](../examples/demo/README.md): running the demo application

## Maintaining

- [`../CONTRIBUTING.md`](../CONTRIBUTING.md): development commands, checks, commit rules
- [Release](release.md): crates.io releases and the owner's steps
- [CI](ci.md): jobs, containers, the database matrix
- [Backlog](backlog.md): task briefs and the task index

Coding agents: [`../AGENTS.md`](../AGENTS.md) and [`agents/`](agents/).

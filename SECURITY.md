# Security policy

xitekit-rs builds the pages and JSON answers of admin panels and client cabinets, so a bug here
can expose data across tenants or actors. Reports are welcome and handled privately.

## Supported versions

The crates are pre-1.0 and not published. Only `main` is supported: fixes land there, and
downstream apps pin a commit. After 1.0, the latest 1.x release is supported.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: open the repository's **Security** tab and choose
**Report a vulnerability**. Please do not open a public issue, pull request or discussion for a
suspected vulnerability.

Include what you can: the affected crate and commit, the builder or adapter call involved, a
minimal reproduction (synthetic data only), and the impact you see.

We aim to acknowledge a report within 3 working days and to share an assessment within 10
working days. Fixes are released on `main` first; the advisory is published once a fix is
available, crediting the reporter unless they ask otherwise.

## Scope

In scope, for example:

- data outside the actor's scope reaching a page, a JSON answer, a header or a log (a hidden
  column, field or command, another tenant's row, a masked or secret value in clear);
- an authorization bypass in a request helper (options, resolve, validate, generate, reveal,
  reorder, uploads, palette, notifications, charts, activity pages, phone or two-factor flows);
- account or phone-number enumeration through the auth flows;
- injection through values the library passes on (SQL, HTML attributes, URLs), cross-site
  scripting in carried markup, an open redirect;
- a secret, token or one-time code leaking into props, URLs, flash, logs or error messages;
- a serialization check that fails open.

Out of scope:

- bugs in an application that uses the crates against their documentation (for example a
  handler that skips the documented authorization call);
- vulnerabilities of laravel-rust or other dependencies (report them upstream; we track the
  fix here);
- missing hardening that the spec leaves to the application, such as HTTP security headers
  outside the provided middleware;
- issues that need a compromised server, database or runner.

See [`docs/security.md`](docs/security.md) for what the library guards and what stays the
application's duty.

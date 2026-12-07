# Security checklist

Part A is for changes to this repository; part B for every screen, form, command or endpoint
an application builds with it.

## A. Before every push to this repository

Walk the whole diff from `origin/main` through this list.

1. **Contract.** Follow the pinned spec (`spec.lock` / `vendor/xitekit-spec`) exactly. After a
   D35+ repin, follow that new pin. No silent divergence: choices go in the commit body and
   `CHANGELOG.md`. Do not decide spec questions yourself and do not edit the spec repository.
2. **URLs and keys.** `localHref` / `endpoint` / D25 (`encodeURIComponent`) stay enforced. A
   target that is not same-origin is a failure (today `command_answer` / `save_answer` answer
   500), never an open redirect. Row keys stay `common.schema.json#/$defs/key`.
3. **Secrets.** No password or secret echo in answers, logs, flash, throttle messages, or
   tests. Password paths are not trimmed (`PASSWORD_VALUES`). Fixture and demo data is
   synthetic (`example.test`) only.
4. **Injection.** Typed filter and search values are never interpolated into SQL by the
   library; the application receives typed values and binds them. Control characters must not
   reach the application as accepted text values (today: 422 for filter text, cleaned terms
   for search). Do not weaken that.
5. **Fail closed.** Serialization and parse of illegal schemas keep failing. Hidden / gated
   entries stay absent. Do not start answering 200 for a case that is 422 or 4xx unless a
   merged D35+ rule says so.
6. **Scope.** Every helper that takes a key from the client takes a `Scope`; out of scope
   answers exactly like unknown. New entry points are listed in `docs/security.md`.
7. **Names.** No private application, company, host, or person names in this public
   repository or a commit message.
8. **Checks.** `scripts/check-all.sh` (`docs/agents/commands.md`), then an independent review
   of the diff; fix or decline each finding and record the outcome in the commit body.

## B. Every application screen, form, command or endpoint

1. A policy check on every call: the page, each JSON call under `/_xk/`, lazy widgets,
   options, uploads, downloads. A URL on the wire is not a grant.
2. Every client key goes through the resource's `Scope`; a test shows that a key outside the
   scope gets the same answer as an unknown key (`testing::assert_same_answer`).
3. No secrets in props, URLs, filters, sort or search keys, `dependsOn` or flash. Keep them in
   `Secret<T>`; show a created secret once through `SaveResponse::secret`.
4. Every value an actor may not read raw is masked with `Mask`; reveal goes through
   `reveal_request` with its own permission and audit.
5. Gated parts use `.can(..)` / `.visible_if(..)` and the builder is `authorize`d for the
   actor before rendering; a hidden command, option source or generator answers 404, live
   validation or resolve of a hidden field the empty answer.
6. Messages do not reveal whether an account, a record or a unique value exists.
7. No inline scripts, no third-party origins; `SecurityHeaders` stays first.
8. Record keys never come from the framework's `Params` extractor; breadcrumbs, media owners
   (`MediaField`) and tag suggestions (`TagScope`) come from reached records and scopes.
9. Figures (stats, charts, `meta.total`, menu badges), notification content and custom page
   props are computed in the actor's scope.
10. Dependency values (`dependsOn`, resolve, options) are untrusted: re-check them on save.
11. Uploads are served with `untrusted_file`; palette search matches with
    `col(..).contains(q)`, never the raw term as a `LIKE` pattern.
12. Realtime channels are authorized (`authorize_run_channel`,
    `authorize_notifications_channel`).
13. Two-factor stores keep the secret encrypted and recovery codes hashed, and every sign-in
    goes through `TwoFactor::sign_in`.
14. Secrets are compared in constant time.
15. A server-side session driver, `SESSION_ENCRYPT`, and `Secure` / `HttpOnly` / `SameSite`
    cookies.
16. `include=` (D120): offer only relations the actor may see (gate with `.can(..)`), load
    related records through the related resource's scope, and build them with
    `RelatedRow::for_table` over its authorized table.
17. Engine search (D124): the engine query carries the actor's scope (`EngineScope`), every
    candidate goes through `search::rank`'s SQL re-check (scope, filters, `EXISTS` with scope
    per searched relation, no held rows), a row is held in the transaction that hides a
    searched value, and nothing gated, masked, revealable or sensitive is indexed.
18. Denial tests: 403 without permission, 404 out of scope or hidden, 400 without `X-Xitekit`,
    and `testing::assert_no_leak` with another actor's markers.

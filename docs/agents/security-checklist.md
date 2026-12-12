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
7. **Caching and headers.** An answer that carries a grant (a token, a handle, a secret, a
   signed URL, a channel grant) stays exactly `Cache-Control: no-store`; a refusal answers
   the same as an unknown key, also in its headers. `SecurityHeaders` keeps its strict CSP and
   `no-store` defaults (`.cache_control(..)` without `no-store` keeps panicking at start-up).
8. **Per-login state.** Tokens, handles, bound runs and signed URLs stay bound to actor and
   login session, and `signed_in` / `revoke_locked_states` keep ending them.
9. **Names.** No private application, company, host, or person names in this public
   repository or a commit message.
10. **Checks.** `scripts/check-all.sh` (`docs/agents/commands.md`), then an independent review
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
7. No inline scripts, no third-party origins; `SecurityHeaders` (prefer `.strengthen()`) and
   `DocumentHead` are global and before `RequireXitekitHeader`; a custom CSP passes
   `testing::cases::csp_strict_problems`; pages, `/_xk/` and media are outside `cors.paths`
   (D133).
8. Record keys never come from the framework's `Params` extractor; breadcrumbs, media owners
   (`MediaField`) and tag suggestions (`TagScope`) come from reached records and scopes.
9. Figures (stats, charts, `meta.total`, menu badges), notification content and custom page
   props are computed in the actor's scope.
10. Dependency values (`dependsOn`, resolve, options) are untrusted: re-check them on save.
11. Palette search matches with `col(..).contains(q)`, never the raw term as a `LIKE`
    pattern.
12. Realtime channels are authorized (`authorize_run_channel`,
    `authorize_notifications_channel`, the actor's key compared exactly; `trim_strings()` so
    channel names are refused as sent, D137).
13. Two-factor stores keep the secret encrypted and recovery codes hashed, and every sign-in
    goes through `TwoFactor::sign_in`; remembered devices expire, are bound to their actor and
    are revoked on the server (`revoke_devices` on a password change or reset and on "log out
    other sessions"), never only by clearing the cookie; a wrong password answers the same
    with or without a token (D138, D172).
14. Secrets are compared in constant time.
15. A server-side session driver, `SESSION_ENCRYPT`, and strict cookies (D135): HTTPS
    `APP_URL` or `SESSION_SECURE_COOKIE=true` (never `false`), no `SESSION_DOMAIN`, `Path=/`,
    `HttpOnly` except `XSRF-TOKEN`, `SameSite` `lax` or `strict`; every sign-in changes the
    session id and clears the history (`TwoFactor::sign_in` or `signed_in`; a remember-me
    sign-in through `TwoFactor::guard` mounted after Inertia's middleware).
16. `include=` (D120): offer only relations the actor may see (gate with `.can(..)`), load
    related records through the related resource's scope, and build them with
    `RelatedRow::for_table` over its authorized table. Read `include=` only on a plain-JSON
    call (`table_query` does): an Inertia visit with `include=`, a partial reload or a full
    visit, gets the props of a plain load, and a document request embeds no related rows (D188,
    D189, D190). Lazy widget URLs (`table_widget_query`) still read it for any client class.
17. Engine search (D124): the engine query carries the actor's scope (`EngineScope`), every
    candidate goes through `search::rank`'s SQL re-check (scope, filters, `EXISTS` with scope
    per searched relation, no held rows), a row is held in the transaction that hides a
    searched value, and nothing gated, masked, revealable or sensitive is indexed.
18. Uploads (D128): the endpoint answers `Uploads::receive` (404 hidden field before 403, type
    from the content, `no-store`); the save consumes the token and every unusable one is the
    same `422`.
19. Media (D130): one route outside `/_xk/`, checking session, scope and `see` on every
    request, answering `media_answer` (or `media_range_answer` for a `GET` with `Range`, D214) or `Ok(media_not_found())` for every refusal and failure;
    out of CORS, `static_paths` and ETag layers.
20. Signed media (D134): `SignedMedia` URLs issued only to actors who may see the media, in
    `SignedMedia::answer` answers; `verify` before scope and ability; same host for issue and
    serve; the query never logged. Redirect mode (D143): `MediaRedirect` only after
    `verified` and the scope and ability checks, the storage URL never in a payload or a
    log, the storage on another site with private objects, refusals never redirected.
21. Child forms (D131): a `create` ref only for an actor who may write the field and holds
    the child form's ability; the child call checks that ability before `resolve_parent`;
    refusals are `refuse_parent_load()` / `refuse_parent_save(..)`; the header never logged.
22. Runs (D132): `bind_run` where a run starts, `run_is_bound` before a poll looks it up, the
    same bare `404` for unbound and unknown, `ChannelAuthNoStore` on the channel auth route.
23. Every sign-in and actor change calls `signed_in` (or `revoke_locked_states`).
24. Error pages (D127): `ErrorPages` last in `with_errors`, a 404 fallback route, and
    `reference` only from a server-set id; `csrf_errors` registered, so a stale CSRF token is
    `419` (session expiry), not laravel-rust 0.3's `403`; `SessionBeforeCsrf` first in the
    `web` group, so a signed-in plain-JSON call without a session is `401` before CSRF and
    guest endpoints keep CSRF (D169, `.guest(..)` for each one outside `/_xk/auth/`); every
    app page behind `Authenticate` on a server-side session driver, so an ended session's page
    visit is the bare `302` to the sign-in page (D168).
25. Groups and repeaters (D121, D122): `nested_errors` before reading the value,
    `values_for_rules` on save, `ValidateResponse::for_target` on live validation, row keys
    reached through the scope.
26. Activity blocks (D157): every older-entries call checks the page ability, then the record,
    then the block's `see`; each refusal is `bare_refusal(..)` and an unknown block id answers
    the same bytes as a hidden one.
27. Mailed links (D158): `mail_link` from `APP_URL`; the link page through `link_page_answer`;
    only the latest sign-up link of an email works, once, bound to it and expiring; no reset
    mail for a pending email; a sign-up password never becomes active; a refused reset answers
    alike for an account, a pending sign-up and an unknown email, with one hash check on each
    path (D187).
28. External providers (D215): `SocialAuth` for start, callback and the `profile.social`
    actions; links found only by `(provider, subject)`, both unique keys in the database, a
    locked unlink that keeps one way to sign in; links removed on a password reset and an
    administrator's two-factor reset; the session cookie `SameSite=Lax`, an absolute
    `*_REDIRECT_URI`, the provider's subject, tokens and claims never in props, flashes or logs.
29. Denial tests: 403 without permission, 404 out of scope or hidden, 400 without `X-Xitekit`,
    and `testing::assert_no_leak` with another actor's markers.

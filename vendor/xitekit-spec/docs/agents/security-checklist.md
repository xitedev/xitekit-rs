# Security checklist for spec changes

Walk the whole diff (`git diff origin/main...HEAD`, or the staged change) against this list before every commit. It is the agent form of the checklist in `docs/backlog.md` ("Security and contract checklist"), with the rules of `docs/security.md`. xitekit UIs also serve client cabinets used by untrusted people, so every rule is written for a hostile actor.

## Wire

1. **Authorization.** Every endpoint the change adds or touches checks the actor on every call: scope first (`404`), then ability (`403`), with `400` for a missing `X-Xitekit` before both (D24, `docs/security.md` §3). One refusal cause gives one answer, so a refusal is no existence oracle.
2. **Values.**
   - Never send hidden, masked or secret values: not in props, URLs, filters, `dependsOn` queries, error bodies or logs (§4, D74, D112, D113).
   - A created secret is shown once, in a `no-store` answer (§5, D97, D135).
3. **Links.** Use `localHref`, `navHref` or `widgetUrl`, with no open redirect. Computed targets are `endpoint + "/" + encodeURIComponent(String(key))` (D25, D68).
4. **Caching.** Answers that carry personal or secret data expect `Cache-Control: no-store` (§6).
5. **Sessions.**
   - Sign-in rotates the session.
   - Cookies are `Secure`, `HttpOnly` (except `XSRF-TOKEN`), `SameSite=Lax|Strict`, `Path=/`, with no `Domain`.
   - History is cleared at sign-in (§2, §7, D135, D138).
6. **Realtime.** Channels are private and authorized per actor and session. Payloads carry no content (D82, D132, D137).

## Cases and checks

7. **Every new security rule** gets a required access case (`fixtures/access/<case>`, listed in `REQUIRED_ACCESS_CASES` in `scripts/check-cases.mjs`) or an explicit review-only entry in `docs/security.md` §9 and in the decision's "Not yet checked".
8. **Leaks.** A case declares the values an actor must never see as `leaks`, and the runner scans every body for them. A leak entry naming the actor's own name or email lists its guest steps only (D135).
9. **One cause per refusal.** A refused call in a case must be refused for one reason. It names rows or values that it would change, so a server that answers the refusal but applies the call anyway fails `effects.db` (D136).
10. **Negative gates.**
    - Every new checker in `scripts/check-cases.mjs`, `scripts/lib.mjs` or `scripts/validate.mjs` gets a `mustFail` gate in `scripts/check-gates.mjs` that breaks a fixture and expects the failure text.
    - Also add a gate for dropping the case's key steps.
11. **Fixtures are synthetic.**
    - Use example domains, "Acme", the phone numbers already in `fixtures/`, and test-only passwords, TOTP secrets and recovery codes.
    - No real people, tenants or products.
    - `sh scripts/check-scrub.sh` passes.

## Review

12. **Two reviews.**
    - An ordinary change gets an independent review.
    - A security change (authorization, auth, two-factor, secrets, keys, access cases) also gets a separate security review.

    Give each reviewer the diff and the brief, never your own conclusions. Fix each finding, or record why it was declined. Name the reviews in the commit body.
13. **Package duties.** Write down what each package must do (xitekit-rs, xitekit-vue) and hand it over with the commit SHA.

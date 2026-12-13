# Conformance

xitekit-rs **runs the cases** of the spec it pins (D139): the case runner in
`xitekit_laravel_rust::testing::cases` follows the spec's runner profile
(`docs/case-dsl.md`), and the demo's tests run every case under `fixtures/access` through it
with every actor the case lists; the adapter crate's own tests (feature `testing`) run the
`cspStrict`, `cookieStrict`, `cookieRememberDevice` and `cookieTwinNames` vectors. Before running, the runner validates each case file against
its schema (an unknown key fails the case) and aligns the expected steps with the requests by
`id`; a case or actor it cannot run fails, it is never skipped. A failed check or replay
names the case, the spec minor that requires it (`since`), the spec version the runner runs,
then each actor and step that differs. A pass is the passing test of that case: one test per
case.

Which spec minor each release conforms to: [`compatibility.md`](compatibility.md).

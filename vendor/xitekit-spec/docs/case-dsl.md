# Case DSL: version, freeze and runner profile

The case DSL is the format of the conformance cases under `fixtures/` (D126, D139). A backend's test runner reads it to drive real requests and compare the answers. `check:cases` reads the same files to prove that every expected answer is the one the decisions require.

- `docs/case-dsl-reference.md` lists every key of every case file, generated from the schemas.
- `docs/fixtures.md` explains the layout and the oracle behind each kind of case.

**Precedence.** This page is an index. The schema descriptions of the case files, `docs/fixtures.md` and the decisions they cite are normative. Where this summary is shorter or seems to differ, they apply.

## Files

| File | Schema | Holds |
| --- | --- | --- |
| `case.json` | `schema/case.schema.json` | the manifest: `id`, `kind`, `subject`, actors, `clock`, `session`, `leaks`, `since`; for vector kinds, the vectors |
| `input.json` | `schema/case-input.schema.json` | what the backend declares: resource and scope, table, form, dashboard, detail, auth, notifications, palette, media, realtime, change log |
| `actor.json` | `schema/case-actors.schema.json` | the actors: id, abilities, roles, attributes, credentials and two-factor material |
| `seed.sql` | — | the synthetic rows; `check:cases` runs them on SQLite, so keep them portable SQL |
| `request.json` | `schema/case-request.schema.json` | the ordered steps one actor sends, and `vars` |
| `expected.<actor>.protocol.json` | `schema/case-protocol.schema.json` | the expected answer to every step, and `effects` |
| `expected.<actor>.schema.json`, `*.rows.json` | the payload schemas | whole expected payloads that a step names by `bodyFile` |

## Version and freeze

The DSL version is the `$v` of `case.json` and `input.json`, which is `1`. Request, protocol and actor files carry no `$v` of their own; they follow their `case.json`. `$v` stays `1` through every 1.x release and changes only with a major version that changes the DSL (D98).

From 1.0.0 the DSL is frozen at version 1 for the whole 1.x line. Before 1.0.0 the same rules guide changes, and a pre-release may still break them under the pre-release rules of `docs/versioning.md`:

- **Closed objects.** Every fixed-key object in the case schemas is closed (objects keyed by names, such as `vars`, `headers` or `effects.db`, take any name). A runner MUST fail a case file with an unknown key instead of ignoring it, because an ignored request or expectation key would let a case pass without checking anything. This is unlike payload consumers, which ignore unknown keys (D115). The `unknown-*` fixtures under `fixtures/case*/invalid/` are the negative control: a runner MUST refuse them.
- **New keys.** A new key, request step option, expected-step check or case kind is a Minor change to the DSL. It comes with a decision, the reference regenerated, valid and invalid fixtures, a gate, and a "Behaviour to adopt" line when runners must support it. When a required case starts to use it, that case change follows D116 below.
- **Breaking changes.** Changing the meaning of a key, removing one, or making an optional key required is Breaking (`docs/versioning.md`).
- **Fixture changes.** Fixture expectation changes follow `docs/versioning.md` and D116: a required case that adds a new requirement is Breaking; one that checks an existing rule is Minor.

## Runner profile

A package may claim that it **runs the cases** only if its runner supports everything below for every case under `fixtures/access/` and every actor each case lists, and never skips a case or an actor for any reason: what it cannot run fails. Vector cases (`kind` other than `scenario`) are run by the package's own unit tests against its codecs, where the package has that codec; a runner that claims the cases runs the `cookieStrict`, `cookieRememberDevice`, `cookieTwinNames` and `cspStrict` vectors too, because the scenario checks use those functions. A package without a case runner states its conformance by behaviour (D53) and may not claim that it runs the cases or conforms to a 1.N version by them.

Before running, the runner validates every case file against its schema (closed objects included) and checks that the steps of each `expected.<actor>.protocol.json` align one to one, by `id`, with `request.json`.

### Test adapter (the backend side)

- **Seed.** Load `seed.sql` into a fresh database per case and actor, and map `input.json` onto the backend's declarations:
  - resource, scope, table, form, dashboard, detail, auth, notifications, palette, media, realtime, change log (D249);
  - throttles and the remember-device lifetime;
  - activity and palette cursor lifetimes (`cursorMinutes`) and the idle session lifetime (`idleSession`, D161); without `idleSession`, keep every login session alive across the case's gaps.

  A backend that cannot express a declaration fails the case.
- **Actors.** Provision each actor from `actor.json`:
  - abilities, roles and attributes;
  - password and reset token;
  - two-factor secret, recovery codes and last step;
  - phone.

  `session: "guest"` starts signed out; otherwise the adapter signs the actor in before the first step.
- **Clock.** Freeze the server clock at `clock`. A step with `at` moves it to `clock + at` seconds. Nothing else moves it.
- **Transport.** Present every request as HTTPS, and report `Set-Cookie` as the list of lines the application sent, never joined (D135). An `OPTIONS` step gets the application's real answer, not a framework default.
- **Fakes.** Fake outgoing mail and SMS: record what is sent instead of sending it, and compare it with `effects.sms` where a case lists it (D111). Record each mail's address, purpose and link; where a case lists `effects.mail` (D158), after every step compare the mails of that step with the entries naming it, in order, store each mail's link under its `capture` as a `localHref` (path and query), usable from the next step, and fail a link that is not on the application's own origin (also under a forged `X-Forwarded-Host`). At the end of the case, fail any answer body or `Location` that carries a captured mail link (except the answer to the step whose `url` is that link) or a token captured from a link page (except that page's own answer). In phone cases, never generate an all-zero code, and lift the per-session and per-client caps while keeping the per-number limits (D111).
- **Limits.** In an `auth` case with `sameAs` steps, and in one with `effects.mail` (D158, whose steps fail one password more often than a login limit allows: there only the login and reset submit limits, also when it carries `sameAs` pairs (D187); per-address mail and resend limits stay, D106, D111), lift the D26 submit limits for the case, as D106 defines; a run that cannot lift them fails. A case that declares `auth.loginThrottle` (D178) sets the login limit to it instead and lifts nothing: an empty limiter on the case clock, every step from one client address. A notifications case lifts nothing (D156).
- **Synthetic files.** Store media rows as the synthetic file of their `kind` (D126, D130).
- **Signing.** Sign media URLs with the server's own signer, and verify them with the server's own verifier (D134). With `media.signed.redirect`, back the media table with a fake storage on `origin` whose temporary URL for a media row is `<origin>/<media table>/<id>/<name>` with the expiry in `expiresParam` as Unix seconds and the disposition override in `dispositionParam`, and issue them through the production code path (the media library's temporary URL, D143).

### Requests

The request rules are in `schema/case-request.schema.json` and `docs/fixtures.md` ("Placeholders, multipart and preflight steps" and the header rules after it). In short:

- **Order and session.** Send the steps of `request.json` in order, one actor at a time, in one browser-like session with a cookie jar.
- **Default headers.** For a step without `headers` the runner sends the session cookie plus:
  - on a `/_xk/` URL, `Accept: application/json` and `X-Xitekit: 1` (D24);
  - on a `GET` of the case's `table.url`, the plain-JSON table call with the same two headers;
  - on a `GET` of any other page URL, an Inertia visit with `X-Inertia: true` and `X-Inertia-Version` (D30, D48).

  With `headers`, it sends exactly those headers plus the session cookie (and `X-Inertia-Version` on an Inertia `GET`). An `OPTIONS` step sends only its `headers`, with no cookie and no CSRF token.
- **CSRF and content type.** Every other step except an `anonymous` one gets the body's `Content-Type` and the session's CSRF token; a `csrf` step gets the cookies without a valid token, with `Sec-Fetch-Site: cross-site` (D225).
- **Placeholders.** Substitute `{{name}}` in one pass from earlier `capture` values of the same actor (its `as` steps included), else from `vars`, but never the fallback of a name an `as` step captured (fail the step instead, D151); a value inside a URL is inserted with `encodeURIComponent`, a URL that is exactly one placeholder is inserted raw and must be a `localHref` outside `/_xk/`, and a body string that is exactly one placeholder keeps the captured JSON type.
- **Bodies.** Send `body` as JSON. Build `multipart` bodies with the synthetic files of `kind`, in order, sending the declared `filename` and `mime` as written.
- **`restart`.** End the browser session:
  - a `restart` step with `at` moves the clock first, then signs in again;
  - outside `auth`, drop every cookie, leave the old server session alive and sign the same actor in again through the test adapter; captured values survive it (D126);
  - in `auth` cases, drop only cookies without `Expires` or `Max-Age` and keep persistent ones (D91).
- **`jarFrom`.** Send the step with the cookies the jar held just before the named sign-in step, discard the answer's `Set-Cookie`, and fail the step if that snapshot holds no cookie (D135). A plain-JSON challenge submit with `jarFrom` (D173, after the challenge's cap) names an earlier submit on it and is sent the same way, with the cookies from before that submit.
- **`tamper`, `queryFrom`, `anonymous`.** Follow the schema descriptions exactly (D134). A `tamper` step sends one request per alteration, and every one gets the expected answer. `anonymous` sends no cookie and no CSRF token for that step only (D169).
- **Idle sessions.** In a case with `idleSession`, keep and send the session cookie whatever its `Expires` or `Max-Age` says, until a `restart` or the server sets a new session cookie (a line that clears it is ignored), so only the server's own check ends an idle session (D161).
- **Remember-device.** In a case with `auth.rememberDevice`, keep the last issued device cookie until the case ends, ignoring its expiry and every line that clears it (D138).
- **`deviceOf` and `account`.** For a `deviceOf` step, earn the named other actor's device cookie just before the step in a separate jar (its password, then its TOTP code at offset 0 with `remember_device: true`; fail unless the challenge answers 200 to `auth.home` and issues the cookie), then sign the other actor in from a fresh jar holding only that cookie and fail unless its password alone skips the challenge, then send the step with that cookie in place of the running actor's; neither sign-in is a case step or scanned. For an `account` step, after its `restart` and before its request, change the running actor's password (`password`) or end its other login sessions (`other-sessions`) through the test adapter by the application's own path, and add a new password to the automatic leak values (D172).
- **`as`.** Send the step as the named other actor, in a separate login session of its own: a real server sign-in through the test adapter before its first `as` step, its own cookie jar and CSRF token, never restarted (a `restart` of the running actor does not touch it), set up afresh with the database for each running actor, at the current case time. Default headers as for any step, or exactly its `headers` plus that session's cookies and CSRF token. Its captures feed the running actor's placeholders; the running actor's leak scan skips its answer; `effects` include its writes (D151).
- **`becomes`.** Before the step, give the running actor the roles, abilities and attributes of the named profile of `actor.json` through the test adapter, by the application's own path for such a change (the call an administrator's change makes), writing the user store only: never touch sessions, signed-URL or handle stores or figure caches. Keep the running actor's id, login session, cookies and CSRF token. The change lasts for the rest of the run, until a later `becomes`, and is set up afresh for each running actor. Only in `access/dashboard-widgets`, `access/signed-media`, `access/signed-media-redirect`, `access/child-handle`, `access/search-engine-scope` and `access/detail-activity` (D175). A runner's own tests show the login session, cookies, CSRF token and actor id are unchanged across `becomes` (D153).
- **`headAs`** (D196). After both steps ran, compare the actual `props.xk.head` of the `headAs` step and of the step it names with `title` removed from both, as deep equality of canonical JSON; a key on one side only fails, and so does a named step that did not run. `ignore` and `has` of the expected steps do not apply to this comparison.
- **`factor` and `sameAs`.** `factor` is read only by `check:cases`; the runner sends the body as written, except a `totp` factor with `uri` (D155): replace the `TOTP` marker of `values.code` with the RFC 6238 code of the secret in the captured `otpauthUri` (its `algorithm` and `digits`, 30-second steps) at step `floor(time / 30) + offset`, and fail the step if the name was never captured, the URI's `secret` differs from `/setup/secret` of its answer or is not base32, or the URI names a `period` other than 30 or an unknown `algorithm`. A `sameAs` step is also compared by the runner: its answer must equal its twin's as D106 defines (visits including `props.xk.head`, D174; a D172 device pair: status, `Location` and body unchanged); in a notifications case (D156) and a detail case (D175: an unknown activity block against a block that became unseen, same query, both `404`) the two answers must have the same status, the same headers except `Date` and `Set-Cookie`, and the same body bytes; in every pair `twinCookieNames` of the two answers' `Set-Cookie` lines are equal (D174: each name, `; cleared` when the line clears it, sorted); headers are compared as D159 items 1 to 3 define (request ids by presence, shape and freshness, CSP nonces of the same length as `'nonce'`).

### Expected answers

The comparison rules are in `schema/case-protocol.schema.json` and `docs/fixtures.md`. In short:

- **Status and location.** Compare `status`, or `statusIn` for `OPTIONS` steps (and the D163 foreign `POST` and the D199 signed-in visit of a sign-in page, `[200, 302, 303]`, both without a body: only the status and the headers are compared; D214: `[200, 206]` with `file.range` on a served `Range` of the media endpoint or a signed URL (D217), D216: `[200, 416]` on one past the end of the file or reversed, D218, see `file`), and `location`. In an `auth` case a `GET` step that expects 302 accepts 302 or 303, and a step with `schema: "auth.schema.json#/$defs/response"` compares only `/redirect` (D91), except on enumeration pairs (D106) and on the sign-up and reset-request steps of a case with `effects.mail` (D158), which compare the whole body.
- **Bodiless steps.** A step with none of `body`, `bodyFile`, `schema`, `file`, `export` and `document` expects no body: 204, 302 and 303 are empty; 400, 401, 403 and 404 are empty or exactly `{message}` (401 since D161); a 429 is exactly `{message}`.
- **Headers.**
  - Compare `headers` case-insensitively by name and exactly by value; `null` means the header is absent.
  - `headersLike` holds a regular expression matched case-insensitively against the whole value, repeated headers joined with `, `; a missing header fails.
  - Apply `csp: "strict"` with `cspStrictProblems`.
- **Cookies.** Run `setCookies: "strict"` and `rememberDevice` with `setCookiesStrictProblems` and `rememberDeviceProblems` over the raw `Set-Cookie` lines, at the step's case time (D135, D138).
- **Bodies.**
  - Validate a body against `schema` and compare it with `body` or `bodyFile` as canonical JSON, byte for byte, after removing the `ignore` pointers. Every `ignore` pointer must exist in the answer.
  - On a schema-only `200` page step, `has` asks only that the pointers exist, and `bodyValues` compares the values at its pointers.
  - `pageTitle` (D177) cleans each source of the page's own title as D125 item 2 says (`props.xk.head.title`, the last title of `props.xk.page.breadcrumbs`, of `props.schema.breadcrumbs` and of `props.schema.page.breadcrumbs`, `props.schema.title`) and requires every non-empty one to equal `pageTitle`; a page without one conforms.
  - `document` accepts an HTML page without comparing it.
  - `export` (D245) requires a `200` file of that `format`: for `csv` the runner strips one UTF-8 BOM (which must be there), requires CRLF line ends, parses RFC 4180 with the table's delimiter and compares the fields as strings; for `xlsx` it opens the ZIP, requires exactly one worksheet, no `<f>` element, no `t="str"` cell, no `definedName`, no external link part, no external hyperlink relationship, no data validation or conditional format and no part that is not XML, decodes the `_xHHHH_` escapes, and compares each cell as `{s}` (shared or inline string), `{n}` (number, compared as its plain decimal text) or `null`. The leak scan reads every CSV field and the text of every XML part of the XLSX.
  - `file` requires the served bytes to equal, byte for byte, the synthetic file of that `kind` (D130). With `range {start, end}` (D214), a `200` answer is the whole file with no `Content-Range`, and a `206` answer is bytes `start` to `end` of it with `Content-Range: bytes <start>-<end>/<size>`, size being the whole synthetic file's. A `range` whose `start` is at or past the file's size (D216) goes with `statusIn [200, 416]`: a `200` answer is the whole file with no `Content-Range`, a `416` answer has no body, `Cache-Control: no-store` and `Content-Range: bytes */<size>`, and of the step's `headers` only those two and a pinned-absent `Access-Control-Allow-Origin` apply to it. A reversed `range` (`start` after `end`, D218) is invalid and goes with `statusIn [200, 416]` too; a `range` whose `end` is at or past the size and whose `start` is inside the file (D218) goes with `[200, 206]`, the `206` being bytes `start` to the last byte with `Content-Range: bytes <start>-<size - 1>/<size>`. A suffix `Range: bytes=-<n>` or an open-ended `bytes=<start>-` (D220) pins `range` as the bytes it asks for (the last `n`, or `start` to the last byte) with `[200, 206]`; a multi-range or a `Range` with `If-Range` pins no `range`: `status 200` with the whole `file` and `Content-Range` pinned absent.
  - `temporaryLocation` parses the `Location` of a `302` as an absolute URL without userinfo or fragment and requires its origin to be `origin`, its path to be `path`, `expiresParam` exactly once as Unix seconds after the step's case time and at most `maxSeconds` after it, `dispositionParam` exactly once equal to `disposition` when given and absent otherwise, and no value of the request's own query in it; the runner does not follow it (D143).
- **Captures.** Keep `capture` values for later steps. A capture fails the step when its value is missing; a `header:` capture needs exactly one such header.
- **Effects.** After the last step, compare `effects.db` (the listed rows and columns; a column that `input.json` declares as a `repeater` is compared as parsed JSON, D142), `effects.audit` (the complete list of entries, in order) and `effects.sms` (the complete list of messages). An absent `effects` key asserts nothing.
- **Leaks.** Scan everything the actor receives, on every step but its `as` steps: bodies (error bodies included, and JSON after decoding), `location` and other headers, and every request of a `tamper` step. The values are the case `leaks` that apply to that actor and step, plus the automatic ones: every captured value in later answers (D126); in form cases every non-empty password value the actor submitted; in `auth` cases the actor's own password, reset token, two-factor secret, recovery codes and every submitted `totp` or `recovery` code (D91). A value matches as a substring and, when it has 7 or more digits, also on its digits alone. Any hit fails the case.

### Reporting

A runner reports each case per actor as passed or failed, with the first failing step. It also states the spec version it runs.

# Saves, commands and links

Save and command answers, and the link types.

## Saves and commands

`save_answer(&request, SaveResponse)` answers a successful save of a page form without a
preset: `200` with the whole `saveResponse` (`status`, `message`, `model` with `updatedAt`,
`redirect`) for a JSON client, `303` to `redirect` (or the form's page, from `PageForm`) for an
Inertia visit.

**Optimistic lock (Q22, D67).** `FormModel::new(key).updated_at(..).version(..)` sends the lock
with the form; `version` (1 to 128 characters of `[A-Za-z0-9._~-]`, a per-write counter or a
random value, a keyed MAC if derived from content with hidden or masked inputs) is the lock
when present. Read the lock with `save_lock(&mut request).await?` (a `SaveRequest`; behind
`FormValues` too) and refuse with `save.conflicts(&stored)`, where `stored` is the record's current `FormModel`: a different or
missing `version` conflicts when the record has one, else a different or missing `updatedAt`.
`save_conflict(&request, ConflictResponse::new().message(..).version(..), key)` answers `409`
with the current lock (never the values) to a JSON client and the `303` of D20 with the message
under `key` to an Inertia visit. Return the new lock in `SavedModel::version`. The objects are
closed: send `version` only to clients on spec 0.5.0-alpha.10 or later. `FormValues` keeps
the lock aside (`_xk_lock`) before it moves the values up, so a field named `version` cannot
replace it.

**Row and global actions (D39, D40).** One route serves every `action` command of a table,
`POST {endpoint}/buttons/{key}`. `button_request(&mut request, &table, &key, page, &scope).await?`
reads the body (`rowKey`, `return`; other keys ignored) and resolves the command with
`Table::button_call`: with a `rowKey`, the row action of the key, else the global one; without
one, the global action, else `422` under `rowKey` when only a row action has the key; `404` for
a key without an action (bulk keys included). Command keys are unique within each of
`buttons.global`, `buttons.row` and `actions` (checked when the table is serialized); the same
key may live in two of them. A row action's row is reached through the actor's scope:
`button.row()` is the reached record, and a row outside the scope is the same `404` as a key
that names no row. The `Button` it returns answers per client:

| | plain JSON (`X-Xitekit: 1`) | Inertia visit |
| --- | --- | --- |
| `button.answer(CommandResponse)` | `200` `buttonResponse` | `303` to `redirect`, else to `return` when it is a `localHref` of the table page, else the bare page path (never the `Referer`; `landing`) |
| `button.refuse(message)` | `422` under the command key | `303` back, the message in the next visit's `props.errors` under the command key |
| `button.conflict(message)` | `409` `{message}` | as `refuse` |
| `button.throttled(&error, message)` | `429` with `Retry-After` and `{message}` | as `refuse`, without `Retry-After` |
| `button.forbidden()`, `button.not_found()` | `403` / `404` `{message}` | the same, never an error page or a redirect |

A handler returns `Result<Answer, Answer>`: a framework error raised with `?` (a failed
`authorize`) becomes an `Answer` too, `403` and `404` as plain `{message}` for every client.
A document request (no `X-Inertia`, no `X-Xitekit`) is `400`. Widget tables call their actions
as plain JSON, so they never get a `303`. `command_answer(&request, CommandResponse, back)`
stays for a route that does not use `button_request`: it answers success like
`button.answer`, with `back` (the table's page) when the answer has no `redirect`. Both return an `Answer`; `.flash(key, value)` flashes a toast for the
next page of an Inertia visit. A target that is not a same-origin `localHref` is a `500` for both
clients. `SaveResponse` is checked both ways (plain text up to 4000 characters, `updatedAt` a
UTC instant).

A command route whose handler only redirects (`Redirect::to(..)`) can sit behind
`PageForm::command(back)` instead: a JSON client gets `buttonResponse` `{"redirect": target}`,
an Inertia visit gets the `303`, and an off-site target is a `500` for both. Use `command_answer`
in the handler when the answer carries `notify` (toasts), or when the handler builds the answer
anyway; use `PageForm::command` when it only redirects. Data flashed on a redirect behind
`PageForm` stays in the session for a JSON client, so toasts belong in `command_answer`.

Row-specific confirmation text (D96): `table.row_confirm(row, "cancel", |row| Some(format!("Cancel
order {}?", row.text("number")?).into()))?` adds `rows[].confirms.cancel`. The closure sees only
the row's key and the display text of cells in columns sent to the actor that are not masked
(`RowNames`); what it read is recorded, and when the row is sent an entry whose key or cells
changed, were masked or are no longer sent is dropped. Only `row_confirm` and reading JSON write
`confirms`. The library guarantees only what `RowNames` hands out: anything the closure
captures from elsewhere (the record, a revealed value) is the application's to keep out. The
text is plain, with no placeholders. An entry only rewords a confirmation the command shows
anyway (its `confirm` or D87's default; the closure is not even called otherwise) and never
weakens `danger`; blank (ECMAScript `\s` only) or too long text fails, and entries for commands
the table does not send to the actor, or that the row does not show, are dropped before the data
goes out. Sending `confirms` only to renderers on 0.6.0-alpha.18 or later is the application's
job: rows are closed objects, so an older renderer refuses the whole answer.

## Links

Two rules, both checked when serialized and deserialized:

- **Action targets** are same-origin `xitekit_core::LocalHref`s
  (`common.schema.json#/$defs/localHref`): `AuthResponse.redirect`, `SaveResponse.redirect`,
  `CommandResponse.redirect`, `FormPage.redirect_after_save`, command `href`,
  `ClientAction::Url`, row links (`Row::link`) and the `url` of a Xitekit page (`Envelope`).
  One leading `/`, no scheme, no `//host`, `/\host` or `\\host`, no backslash, whitespace or
  control character anywhere, no empty, `.` or `..` segment, no `%2e` / `%2f` / `%5c` in the
  path (`check_local_href`).
- **Auth links** (`AuthLinks`, `forgot` and `register`) are `xitekit_core::NavHref`
  (`common.schema.json#/$defs/navHref`, D21): a `LocalHref`, or `https://host[:port]` plus
  path, query and fragment, so sign-up can live at an external identity provider. No
  `http:`, other scheme, `//host`, userinfo (`https://app.example@evil.example`), backslash,
  whitespace or control character (`check_nav_href`). They are links only, never submit or
  redirect targets.
- **In-app links** (D68): breadcrumbs, back links, the layout brand `href` and the stat card
  `href` are `LocalHref`. A menu item's `href` is a `LocalHref` unless the item is
  `MenuItem::external()`, and an external item is followed with `get` (checked when
  serialized and read).
- **Display links** that may leave the app (external menu items, cells, avatar, media) are
  `xitekit_core::Href` (`common.schema.json#/$defs/href`): a path (`/x`, not `//x` or `/\x`),
  `?query`, `#fragment`, `http(s)://`, `mailto:` or `tel:`, with no whitespace or control
  characters (`check_href`). (Notification `url`s are `localHref` since D21; this crate has no
  notification type yet.)

Form and table endpoints and lazy widget URLs follow `common.schema.json#/$defs/endpoint`
(`is_endpoint`; never `/` and never ending in `/`). Every URL the client computes from an
endpoint is `endpoint + "/" + suffix` and must be a `localHref`, length included (D25): a form
checks its update target `endpoint/encodeURIComponent(key)` (`encode_uri_component`),
`validate` and, with dependent fields, `resolve`; a table checks the targets of what it sends
(`buttons/{key}`, `actions/{key}`, `selection`, `reorder`, `reveal`). `target_problem` tells
why a target fails. Command keys, field names and string row keys, which the client appends to
endpoints, are checked too (`is_command_key`, `is_name`; a `Key` is never `.` or `..` and never
contains `/` or `\`), as are
the names the client puts in queries or reads cells by: column, filter and quick-filter names,
cell keys and row buttons (`is_name`, `is_command_key`), sort and search keys (`is_path`), and
sort expressions (`is_sort_expression`). Form, table, dashboard, widget and menu ids, and the
form a `FormRef` opens (the client loads a form by its id), are identifiers (`is_identifier`):
never a path or a dot segment.

Strings that land in HTML attributes are checked as well: every `class` (fields, columns,
commands, cells, rows) is a `cssClass` without `<>"'` or a backtick (`is_css_class`), and field
`attrs` take no event handler (`on*`) or `style` key (`is_attr_name`), only scalar values, and
no `value` on a password input.

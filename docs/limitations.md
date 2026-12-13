# Not covered yet

What the crates leave to the application, and the rules the types leave to the schema. Files and media: [`guide/files-and-media.md`](guide/files-and-media.md).

- Reorder, selection, bulk runs and reveal have request types, parsers and scoped request
  helpers ([D34](guide/tables.md#reorder-d34-d52), [Selection, bulk actions and reveal](guide/tables.md#selection-bulk-actions-and-reveal)), not routes or
  storage: moving rows, storing the selection, running the action and persisting the audit
  entry stay the application's. A selection does not remember the filters `all` ran under.

- String patterns and lengths the types leave to the schema: color and icon tokens, field
  `rules` items, `autocomplete`, `lockedState.token`, `media.mime`, `clientAction.event`,
  `locale`, the form and table `i18n` namespace token, `can` keys, the notification `channel`,
  and the 4000-character limit of plain text (titles, labels, messages; a `SaveResponse`
  checks its own). The golden tests
  validate builder output against them. Checked both ways: URL, markup and identifier
  carriers, `xk.i18n`, sizes, `pollMs`, `perPage` and `perPageOptions` (1 to 500 rows), toast
  ids, badge texts, and the lists the types model with `uniqueItems` or `minItems` (sort and
  search keys, `dependsOn`, `dependsOnSensitive`, `translatable`, `perPageOptions`, row
  `buttons`, `FormRef.fill` keys), plus unique input names in a form (D28) and labels of
  application fields on preset forms (D29).

- Keeping the submitted (non-password) input for the visit after a failed or throttled submit:
  no input is flashed (gap 5); D50 makes the kept email a SHOULD.

- Cross-key rules that the flat `Field`, `Column` and `Command` types leave to the schema (keys
  per type, command scope and kind, phone numbers): the list is pinned in
  `crates/xitekit-core/tests/fixtures.rs` (`SCHEMA_ONLY`), and the golden tests validate builder
  output against the schemas.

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

- Table export (D245): the file is built in memory and answered whole, bounded by `maxRows`
  (at most 100000); streaming from a database cursor and queued exports to storage are not
  offered. The XLSX writer covers what the spec allows (inline strings, numbers, dates) and no
  styling. Counting, reading and ordering the rows, the audit log and the routes of unknown
  table ids stay the application's. A column with `dependsOnSensitive` is exported as the
  actor sees it on the page; only `sensitive` columns take a file mask (D245 names only those).
- Accent folding (D247): `SearchSpec::fold_accents` and `fold_accents` are offered; the
  adapter's `sql` search condition refuses a spec that folds (fail closed) until it builds the
  per-dialect expression, so an application folds through its own query or an engine.
- Saved views (D246): page tables only; a lazy dashboard table widget with `features.history`
  has no views endpoints yet. Deleting views with their user, membership or table is the
  application's (`ViewStore::delete`, or a cascade on its own tables). The view limit is
  counted then inserted, so saves at the same instant may pass it; a racing default leaves
  two stored defaults until the next default write, and reads report only the newest.

- The development MCP server (D248, [`guide/coding-agents.md`](guide/coding-agents.md)) cannot
  run a page in a rolled-back transaction (gap 24): its page tools need read-only database
  connections. Doctor has no `config.trusted-proxies` finding (the adapter cannot read the
  framework's trusted proxies) and no `page.rule` (typed pages refuse rule breaks when built).
  Split writer/reader connections are refused. On MySQL the demo's end-to-end tests are skipped.

- The change log (D249, [`guide/change-log.md`](guide/change-log.md)) does not detect
  encrypted casts or attributes hidden from serialization by itself: list them in
  `ChangeLogged::SECRET`. `console` and `queue` origins are set only where the application
  wraps the command or job in `with_origin` (and carries `current_origin()` into a job it
  dispatches); otherwise such writes read as `system`. The entry shares the write's
  transaction only while the activitylog database connection is the default one; with a
  separate `database_connection` the spatie crate writes after the commit. An update that
  changes only undeclared non-scalar attributes still writes an entry with no attribute
  changes. Entry `href`s to the subject's own page and the table export are not built, and the
  renderer pin that would hold back the `changes` block from an older renderer is not checked.
  Keys compare as text (`CAST(.. AS TEXT)`), so the record lookups of the list do not use an
  index on an integer key. The writer bridge is pinned to one release of
  `spatie-laravel-activitylog` (`=0.2.6`), whose hooks it implements. The `changes` block of
  an application's own event (`ChangeLog::event`) carries `event: "updated"`, as D250 asks,
  because the spec's block has only the three events; the entry's fields show its own title. An entry
  stored without an event reads as an update. The package's table has no tenant column:
  `ChangeLog::reach` needs one the application adds and fills.
- `spatie::media::MediaField` has no disk of its own: the collection's disk, or the library's,
  goes through the library's `DiskProvider`
  ([`spatie-packages.md`](spatie-packages.md), "Disks resolved at run time").

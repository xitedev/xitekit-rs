# How to add a form field type

Use this guide when a form needs an input that no existing type covers. Check `schema/field.schema.json` first.

A new type is justified only when a renderer needs a distinct control. A string with a pattern, a choice list or a custom widget is usually one of these:

- `text` with `attrs`;
- `select` or `radio`;
- the `component` type.

Follow the steps in order: the version bump rewrites every schema `$id`, so the generated files come after it.

## 1. Decision

1. Find the next free number:

   ```sh
   grep '^### D' docs/decisions.md | sort -t D -k2 -n | tail -1
   ```

2. Add `### D<n>. <Title>` to `docs/decisions.md`, above `## Still open`, with these parts in order:
   - context;
   - numbered items: the wire shape, the value shape, server validation and its `422` keys, renderer duties;
   - **Security**;
   - **Not yet checked**;
   - **Behaviour to adopt**.
3. Decide how the value travels:
   - which JSON type it is;
   - `null` versus empty;
   - trimming (Unicode White_Space, as D37);
   - limits.

   Wire numbers are safe integers. A fraction is a decimal string (D19, D68).

## 2. Schema

1. In `schema/field.schema.json`, add `$defs/<type>` with these parts:
   - `allOf: [{"$ref": "#/$defs/base"}]`;
   - `properties.type: {"const": "<type>"}`;
   - the type's own keys, each with a `description` that cites the decision;
   - `unevaluatedProperties: false`.
2. Add `{"$ref": "#/$defs/<type>"}` to the `oneOf` list.
3. Add the type name to the `enum` of `$defs/base` `properties.type`.
4. Rules JSON Schema cannot express go in `scripts/lib.mjs`. Examples are values inside `form.values`, cross-field rules and masks.
   - Model the checker on `phoneValueProblems`.
   - Wire it into `scripts/validate.mjs` by appending it to the final `return` of `semanticProblems`:

     ```js
     return [...placement, ...payloadProblems(ref, value), ...yourProblems(value)];
     ```

     The checker must ignore values that are not forms, so this is the only edit `validate.mjs` needs.
   - Do not edit the `ref === "form"`, `"page"` or `"resolveResponse"` return lines of `payloadProblems`. Gates in `scripts/check-gates.mjs` replace them as exact text.
5. If the type can be nested inside `group` or `repeater`, add it to `NESTED_TYPES` in `scripts/lib.mjs`, and make the checker walk nested values.
6. If the type can be filled, resolved or masked, follow D70, D94 and D113. If it holds secrets, follow D74 and D112: secrets are never sent in a `dependsOn` query.

## 3. Fixtures

Each schema needs valid and invalid fixtures. Put each fixture where its rule lives:

| Rule | Where |
| --- | --- |
| Rules of the field object (its keys) | `fixtures/field/valid/<type>*.json` and `fixtures/field/invalid/<type>-<rule>.json` |
| Rules of the value inside a form | `fixtures/form/valid/<type>.json` (a whole form with a value) and `fixtures/form/invalid/<type>-value-<rule>.json` |
| A `$def` that other schemas reference on its own | `fixtures/field/defs/<def>/{valid,invalid}/` |

Name each invalid fixture after the rule it breaks: one rule per file. Then run `npm run fix:canonical`.

## 4. Dictionaries (skip if the control shows no fixed text)

If the renderer shows fixed text, such as a placeholder or an action label, add the key to `i18n/en.json` and `i18n/uk.json` only (D129), with the same placeholders. `npm run check:i18n` enforces parity.

## 5. Gates

`check:schema` passing does not prove that the fixtures exercise a checker. Only a gate does. Add a gate in `scripts/check-gates.mjs`:

- **A checker in `lib.mjs` or `validate.mjs`** needs a gate (required).
- **A schema-only rule** may get a gate (optional), as the D112 tag-suggestion gates do.

Put the gate in a group of its own, under a comment that names the decision, next to the other recent groups. Call `mustFail` directly, with `editText` or `editJson` (defined at the top of the file) to break the copy:

```js
mustFail("D<n>: <rule> unchecked", "schema", ["scripts/lib.mjs"], () => editText("scripts/lib.mjs", (t) => t.replace("<a line of your checker>", "<the line disabled>")), "expected invalid, but passed: form/invalid/<type>-value-");
```

The last argument is a substring of the failing check's output. For `check:schema` it starts with `expected invalid, but passed: <schema>/invalid/<file>`. Keep `const` names unique: the file is one module.

## 6. Version bump and changelog

Use a copy-paste bump that reads the current version:

```sh
old=$(cat SPEC_VERSION); new="${old%.*}.$(( ${old##*.} + 1 ))"
sed -i "s/$(printf '%s' "$old" | sed 's/\./\\./g')/$new/g" SPEC_VERSION package.json package-lock.json schema/*.json README.md docs/versioning.md
```

Add `## [<new>] - <YYYY-MM-DD>` at the top of `CHANGELOG.md`, with these parts:

- one line on the kind of change (a new field type is Minor and additive);
- a bullet starting with `**D<n>:**`.

`check:version` requires the heading.

## 7. Generate

```sh
npm run gen:types && npm run fix:canonical && npm run gen:agents
```

## 8. Check

```sh
XK_STRICT_DATA=1 npm run check && npm run check:links && npm run check:agents && sh scripts/check-scrub.sh
```

The full `npm run check` takes several minutes, mostly in `check:gates`. Give the command a timeout of 10 minutes, or run it in the background. While you iterate, run `node scripts/validate.mjs` alone.

## 9. Review and commit

1. Get an independent review of the diff. A security-relevant type also gets a separate security review (`docs/agents/security-checklist.md`).
2. Commit with a message like `feat: <type> field (D<n>)`, following these rules:
   - name the reviews in the body;
   - no `Co-Authored-By`, `Generated-with` or AI trailers, even if your tooling adds them by default.

## Downstream

Two packages implement the type:

- **xitekit-rs**: the builder, the value parsing and the golden tests.
- **xitekit-vue**: the component, the registry and the tests.

Each repository has its own `docs/agents/`. Send them the decision number and the version.

## Traps

- **Closed objects.** A key missing from the schema makes every payload with that key invalid.
- **Leaking values.** A value the actor may not see must not reach the form, and a masked, hidden or invisible field is ignored on save (`schema/field.schema.json` description, `docs/security.md`).
- **Unique names.** Field `name` is unique in the form, nested names included (D28, D121).
- **URLs.** Any URL in the field is a `localHref` (D68).

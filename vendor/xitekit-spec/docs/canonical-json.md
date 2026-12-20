# Canonical JSON

Shared fixtures must round-trip to the same bytes on PHP, Rust, and JavaScript. This file defines that byte form. The checker is `scripts/check-canonical.mjs`.

The rules below apply to every JSON file under `fixtures/` and `i18n/`. They are inspired by [RFC 8785](https://www.rfc-editor.org/rfc/rfc8785) (JSON Canonicalization Scheme) for key order and numbers, with pretty-printing so fixtures stay readable.

## Encoding and layout

- UTF-8, no BOM.
- Line endings are LF (`\n`). CR and CRLF are not canonical.
- Pretty-printed with two-space indent, a single space after each `:`, and a comma at the end of every non-final member or array element line.
- The file ends with exactly one trailing newline.
- No trailing spaces, no trailing commas, no comments, no `undefined`.

## Objects and arrays

- Object keys are sorted lexicographically by UTF-16 code unit order (the order of JavaScript `Object.keys(obj).sort()`). For the ASCII and BMP keys used in this spec, that is the same as Unicode code point order.
- Integer-looking keys (`"2"`, `"10"`) follow that lexicographic order (`"10"` then `"2"`), not JavaScript’s array-index order. The checker writes keys in `Object.keys(obj).sort()` order and uses `JSON.stringify` only for primitives, never for a rebuilt object.
- Sorting is recursive: every nested object is sorted the same way.
- Arrays keep their existing order. Only the objects inside them are sorted.
- Duplicate keys are forbidden.

## Numbers

- JSON numbers, not quoted strings, unless a schema explicitly types the value as a string (for example decimal money amounts).
- No `NaN`, `Infinity`, or `-Infinity`.
- No leading `+`, no leading zeros, no trailing decimal zeros.
- Integers are written without a decimal point or exponent (`1`, not `1.0` or `1e0`).
- Number tokens must match ECMAScript `JSON.stringify` (shortest round-trip form). If a file's number literal does not survive parse-then-stringify unchanged, it is not canonical.

## Time

- Instants are JSON strings, not numbers.
- Canonical form is UTC RFC 3339 with uppercase `T` and `Z`, second precision, and a real calendar date: `2026-12-04T12:00:00Z`.
- Offsets (`+00:00`, `+0000`, `+02:00`), lowercase `t`/`z`, a space instead of `T`, and fractional seconds are not canonical.
- Fractional seconds stay omitted unless a later schema says they are significant; the checker currently rejects them.
- Date-only values (`2026-12-04`) stay dates; do not coerce them into instants.

The checker flags any string that looks like an RFC 3339 / ISO-8601 datetime and is not a valid canonical instant.

## Strings and literals

- String escaping matches ECMAScript `JSON.stringify`.
- `true`, `false`, and `null` are lowercase.

## What the checker does

`scripts/check-canonical.mjs` parses each JSON file under `fixtures/` and `i18n/`, serializes it with lexicographic keys as above plus a trailing newline, and compares the result to the file bytes. A mismatch fails `npm run check:canonical` (and `npm run check:all`). It also rejects datetime strings that are not valid UTC RFC 3339 instants. Files under `tests/canonical/reject/` must fail that check.

## Writing canonical JSON from PHP and Rust

Runners compare bytes, so a backend that emits expected-style output must reproduce this form exactly. Known traps:

**PHP**

- Encode with `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_LINE_TERMINATORS`. Without them PHP writes `\/`, `\u0436` and `\u2028`, which `JSON.stringify` does not.
- Do not use `JSON_PRESERVE_ZERO_FRACTION`: `1.0` must come out as `1`.
- `JSON_PRETTY_PRINT` indents with four spaces. Write your own printer with two spaces, or re-indent, and add the single trailing newline.
- Sort keys yourself, recursively, with `ksort($a, SORT_STRING)`. PHP turns numeric string keys (`"10"`) into integer keys; `SORT_STRING` still orders them as strings, which is what the rules require. Keep empty objects as objects (`stdClass` or `(object) []`), not `[]`.
- `SORT_STRING` compares UTF-8 bytes, which is code point order (see Rust below for when that differs from UTF-16 order).

**Rust**

- `serde_json::to_string_pretty` already uses two spaces and `": "`; add the trailing newline. Keep the `preserve_order` feature off, or sort keys yourself.
- `BTreeMap<String, _>` sorts by UTF-8 bytes, that is by code point. The rule here is UTF-16 code unit order (`Object.keys().sort()`). The two differ only when a key contains a character above U+FFFF and another key, at the same position, a character in U+E000–U+FFFF. If keys can contain such characters, sort with a comparator over `encode_utf16()`.
- `serde_json` formats floats with the shortest round-trip form, like `JSON.stringify`, but exponents differ (`1e21` vs `1e+21`). Fixtures avoid such numbers; decimal amounts are strings.

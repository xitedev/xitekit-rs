#!/usr/bin/env bash
# The MIT LICENSE is present and names the copyright holder; each crate's copy is identical.
set -euo pipefail
cd "$(dirname "$0")/.."
fail() { echo "LICENSE: $*" >&2; exit 1; }
test -f LICENSE || fail "missing"
grep -q "MIT License" LICENSE || fail "not the MIT License"
grep -q "Copyright (c) 2026 xitedev" LICENSE || fail "copyright line changed"
for copy in crates/*/LICENSE; do
  cmp -s LICENSE "$copy" || fail "$copy differs from LICENSE"
done
echo "LICENSE is MIT"

#!/usr/bin/env bash
# Copies SPEC_VERSION, schema/, fixtures/ and docs/ from xitekit-spec at the commit in
# spec.lock into vendor/xitekit-spec, byte for byte. Never edit vendored files
# by hand. The vendored copy is only read by tests; no crate needs it at runtime.
#
#   bash scripts/sync-spec.sh                       clone the public repo
#   bash scripts/sync-spec.sh --from ../xitekit-spec  use a local checkout that has the commit
#   (or set XITEKIT_SPEC_DIR)
set -euo pipefail
source "$(dirname "$0")/spec-lib.sh"

from="${XITEKIT_SPEC_DIR:-}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --from) from="$2"; shift 2 ;;
    --from=*) from="${1#--from=}"; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

version="$(lock_field version)"
commit="$(lock_field commit)"
open_spec "$commit" "$from"
trap close_spec EXIT

spec_version="$(spec_cat SPEC_VERSION | tr -d '\n')"
if [[ "$spec_version" != "$version" ]]; then
  echo "spec.lock version $version does not match SPEC_VERSION $spec_version at $SPEC_COMMIT" >&2
  exit 1
fi

rm -rf "$VENDOR_DIR"
count=0
while IFS= read -r path; do
  mkdir -p "$(dirname "$VENDOR_DIR/$path")"
  spec_cat "$path" > "$VENDOR_DIR/$path"
  count=$((count + 1))
done < <(spec_files "${VENDOR_PATHS[@]}")

echo "Vendored $count files from xitekit-spec@$SPEC_COMMIT ($version)"

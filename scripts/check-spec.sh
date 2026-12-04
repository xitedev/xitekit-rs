#!/usr/bin/env bash
# Verifies spec.lock against xitekit-spec at the locked commit (version, commit,
# schemaSha256) and that vendor/xitekit-spec is identical to that commit
# (no missing, extra or differing files). Used in CI.
#
#   bash scripts/check-spec.sh                        clone the public repo
#   bash scripts/check-spec.sh --from ../xitekit-spec  use a local checkout that has the commit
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

repo="$(lock_field repo)"
version="$(lock_field version)"
commit="$(lock_field commit)"
lock_sha="$(lock_field schemaSha256)"
if [[ -z "$repo" || -z "$version" || -z "$commit" || -z "$lock_sha" ]]; then
  echo "spec.lock must include repo, version, commit and schemaSha256" >&2
  exit 1
fi

open_spec "$commit" "$from"
trap close_spec EXIT

problems=()
spec_version="$(spec_cat SPEC_VERSION | tr -d '\n')"
[[ "$spec_version" == "$version" ]] || problems+=("version: lock=$version spec=$spec_version")
[[ "$SPEC_COMMIT" == "$commit" ]] || problems+=("commit: lock=$commit spec=$SPEC_COMMIT")
sha="$(schema_sha256)"
[[ "$sha" == "$lock_sha" ]] || problems+=("schemaSha256: lock=$lock_sha spec=$sha")

vendor=()
expected="$(spec_files "${VENDOR_PATHS[@]}")"
while IFS= read -r path; do
  if [[ ! -f "$VENDOR_DIR/$path" ]]; then
    vendor+=("missing: $path")
  elif ! cmp -s <(spec_cat "$path") "$VENDOR_DIR/$path"; then
    vendor+=("differs: $path")
  fi
done <<< "$expected"
if [[ -d "$VENDOR_DIR" ]]; then
  while IFS= read -r path; do
    if ! grep -qxF -- "$path" <<< "$expected"; then
      vendor+=("extra: $path")
    fi
  done < <(cd "$VENDOR_DIR" && find . -type f | sed 's|^\./||' | LC_ALL=C sort)
fi

status=0
if [[ ${#problems[@]} -gt 0 ]]; then
  echo "spec.lock does not match the referenced xitekit-spec commit:" >&2
  printf '  %s\n' "${problems[@]}" >&2
  status=1
fi
if [[ ${#vendor[@]} -gt 0 ]]; then
  echo "vendor/xitekit-spec does not match xitekit-spec@$commit (run scripts/sync-spec.sh):" >&2
  printf '  %s\n' "${vendor[@]}" >&2
  status=1
fi
if [[ $status -ne 0 ]]; then
  exit $status
fi
echo "spec.lock matches xitekit-spec@$commit ($version)"
echo "vendor/xitekit-spec matches the locked commit byte for byte"

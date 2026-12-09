#!/usr/bin/env bash
# Waits until a crate version is in crates.io's sparse index, at most 5 minutes, so the next
# crate that requires it can be published (`release.yml`). Read-only.
#
#   bash scripts/wait-for-index.sh xitekit-core 1.1.0
set -euo pipefail

crate="${1:?usage: scripts/wait-for-index.sh <crate> <version>}"
version="${2:?usage: scripts/wait-for-index.sh <crate> <version>}"
[[ "$crate" =~ ^[a-z0-9_-]{4,64}$ ]] || { echo "wait-for-index: unexpected crate name: $crate" >&2; exit 2; }
url="https://index.crates.io/${crate:0:2}/${crate:2:2}/$crate"
agent="${USER_AGENT:-xitekit-rs release workflow (https://github.com/xitedev/xitekit-rs)}"

for _ in $(seq 30); do
  if curl -sSf --connect-timeout 10 --max-time 30 -A "$agent" -H 'Cache-Control: no-cache' "$url" |
      jq -se --arg v "$version" 'any(.[]; .vers == $v)' >/dev/null; then
    echo "$crate $version is in the index"
    exit 0
  fi
  sleep 10
done
echo "$crate $version did not reach the index within 5 minutes" >&2
exit 1

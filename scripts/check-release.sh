#!/usr/bin/env bash
# Whether the tree is ready to publish as the given tag (docs/release.md), without publishing
# anything: both library crates carry the tag's version, `xitekit-laravel-rust` requires exactly
# that `xitekit-core`, and CHANGELOG.md has a dated heading for it. `release.yml` runs it before
# packing and again before publishing.
#
#   bash scripts/check-release.sh v1.0.1
set -euo pipefail
cd "$(dirname "$0")/.."

tag="${1:?usage: scripts/check-release.sh v<version>}"
[[ "$tag" == v* ]] || { echo "check-release: the tag must start with v: $tag" >&2; exit 1; }
version="${tag#v}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] ||
  { echo "check-release: not a semver version: $version" >&2; exit 1; }

metadata=$(cargo metadata --no-deps --locked --format-version 1)
problems=()
for crate in xitekit-core xitekit-laravel-rust; do
  found=$(jq -r --arg c "$crate" '[.packages[] | select(.name == $c) | .version] | join(",")' <<< "$metadata")
  [ "$found" = "$version" ] || problems+=("$crate is version '$found', the tag says $version")
done
req=$(jq -r '[.packages[] | select(.name == "xitekit-laravel-rust") | .dependencies[]
  | select(.name == "xitekit-core") | .req] | join(",")' <<< "$metadata")
[ "$req" = "=$version" ] ||
  problems+=("xitekit-laravel-rust requires xitekit-core '$req', expected '=$version'")
grep -qxE "## \[${version//./\\.}\] - [0-9]{4}-[0-9]{2}-[0-9]{2}" CHANGELOG.md ||
  problems+=("CHANGELOG.md has no heading '## [$version] - YYYY-MM-DD'")

if (( ${#problems[@]} )); then
  printf 'check-release: %s\n' "${problems[@]}" >&2
  exit 1
fi
echo "release: xitekit-core and xitekit-laravel-rust $version match $tag, CHANGELOG dated"

#!/usr/bin/env bash
# Whether the tree is ready to publish as the given tag (docs/release.md), without publishing
# anything: the four published crates carry the tag's version, `xitekit-mcp`,
# `xitekit-laravel-rust` and the facade `xitekit` require exactly that `xitekit-core` (the adapter
# that `xitekit-mcp`, the facade that adapter), and
# CHANGELOG.md has a dated heading for it. `release.yml` runs it before
# packing and again before publishing.
#
#   bash scripts/check-release.sh v1.1.0
set -euo pipefail
cd "$(dirname "$0")/.."

tag="${1:?usage: scripts/check-release.sh v<version>}"
[[ "$tag" == v* ]] || { echo "check-release: the tag must start with v: $tag" >&2; exit 1; }
version="${tag#v}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] ||
  { echo "check-release: not a semver version: $version" >&2; exit 1; }

metadata=$(cargo metadata --no-deps --locked --format-version 1)
problems=()
for crate in xitekit-core xitekit-mcp xitekit-laravel-rust xitekit; do
  found=$(jq -r --arg c "$crate" '[.packages[] | select(.name == $c) | .version] | join(",")' <<< "$metadata")
  [ "$found" = "$version" ] || problems+=("$crate is version '$found', the tag says $version")
done
for pair in xitekit-mcp:xitekit-core xitekit-laravel-rust:xitekit-core xitekit-laravel-rust:xitekit-mcp \
  xitekit:xitekit-core xitekit:xitekit-laravel-rust; do
  crate="${pair%%:*}" dep="${pair#*:}"
  req=$(jq -r --arg c "$crate" --arg d "$dep" '[.packages[] | select(.name == $c) | .dependencies[]
    | select(.name == $d) | .req] | join(",")' <<< "$metadata")
  [ "$req" = "=$version" ] || problems+=("$crate requires $dep '$req', expected '=$version'")
done
grep -qxE "## \[${version//./\\.}\] - [0-9]{4}-[0-9]{2}-[0-9]{2}" CHANGELOG.md ||
  problems+=("CHANGELOG.md has no heading '## [$version] - YYYY-MM-DD'")

if (( ${#problems[@]} )); then
  printf 'check-release: %s\n' "${problems[@]}" >&2
  exit 1
fi
echo "release: xitekit-core, xitekit-mcp, xitekit-laravel-rust and xitekit $version match $tag, CHANGELOG dated"

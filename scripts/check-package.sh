#!/usr/bin/env bash
# What a crates.io package of each published crate (the three library crates and the facade
# `xitekit`) would hold (docs/release.md), without
# publishing anything: sources, README.md and a LICENSE identical to the root one; no tests,
# vendored spec, fixtures or environment files; the adapter also ships its translations
# (`lang/*.json`, XIT-580). `xitekit-core` is also built from its package.
set -euo pipefail
cd "$(dirname "$0")/.."

problems=()
for crate in xitekit-core xitekit-mcp xitekit-laravel-rust xitekit; do
  dir="crates/$crate"
  cmp -s LICENSE "$dir/LICENSE" || problems+=("$dir/LICENSE differs from LICENSE")
  if ! listed=$(cargo package -p "$crate" --no-verify --allow-dirty --list --quiet 2>&1); then
    problems+=("$crate: cargo package --list failed: $listed")
    continue
  fi
  for need in Cargo.toml README.md LICENSE src/lib.rs; do
    grep -qx "$need" <<< "$listed" || problems+=("$crate: the package lacks $need")
  done
  while IFS= read -r file; do
    case "$file" in
      *.env|*.env.*|.env*|*/.env*|*.pem|*.key|*.p12) problems+=("$crate: the package holds $file") ;;
      Cargo.toml|Cargo.toml.orig|Cargo.lock|.cargo_vcs_info.json|README.md|LICENSE|src/*) ;;
      lang/*.json) [ "$crate" = xitekit-laravel-rust ] || problems+=("$crate: the package holds $file") ;;
      *) problems+=("$crate: the package holds $file") ;;
    esac
  done <<< "$listed"
done
# The core has only crates.io dependencies, so its package builds on its own.
cargo package -p xitekit-core --allow-dirty --locked --quiet ||
  problems+=("xitekit-core: the package does not build")

if (( ${#problems[@]} )); then
  printf '%s\n' "${problems[@]}" >&2
  exit 1
fi
echo "packages: xitekit-core, xitekit-mcp, xitekit-laravel-rust and xitekit hold sources, README.md and LICENSE"

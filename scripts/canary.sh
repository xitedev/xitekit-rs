#!/usr/bin/env bash
# Canary: builds and tests the workspace against laravel-rust from git (default: the `0.x`
# branch) instead of the crates.io release that Cargo.lock pins.
#
# It works on a scratch copy of the working tree (tracked and untracked files, minus ignored
# ones), so this repository's Cargo.toml and Cargo.lock are never modified. The git source
# replaces crates.io's laravel-rust through `[patch.crates-io]` (passed with `--config`), the
# same patch an application needs when it takes laravel-rust from git
# (docs/consumer-setup.md). It fails when the patch is not used (the branch moved past 0.3,
# so the crates would no longer build against it) or two laravel-rust packages end up in the
# build.
#
# Environment:
#   LARAVEL_RUST_GIT     git URL   (default https://github.com/laravel/rust-framework)
#   LARAVEL_RUST_BRANCH  branch    (default 0.x)
#   CANARY_TESTS         1 to run the tests after the check (default 1)
#   CANARY_DIR           scratch directory (default: a new temporary one, removed on exit)
#   CARGO_TARGET_DIR     honoured as usual (default: target/ inside the scratch copy)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
git_url="${LARAVEL_RUST_GIT:-https://github.com/laravel/rust-framework}"
branch="${LARAVEL_RUST_BRANCH:-0.x}"
run_tests="${CANARY_TESTS:-1}"

if [[ -n "${CANARY_DIR:-}" ]]; then
  work="$CANARY_DIR"
  rm -rf "$work"
  mkdir -p "$work"
else
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
fi

# Copy the working tree. `git ls-files` also lists tracked files deleted in the working tree;
# skip those.
(
  cd "$root"
  git ls-files -z --cached --others --exclude-standard |
    while IFS= read -r -d '' file; do
      [[ -e "$file" ]] && printf '%s\0' "$file"
    done |
    tar --null -T - -cf -
) | tar -xf - -C "$work"

patch=(
  --config "patch.crates-io.laravel-rust.git=\"${git_url}\""
  --config "patch.crates-io.laravel-rust.branch=\"${branch}\""
)

cd "$work"
echo "canary: laravel-rust from ${git_url} (branch ${branch}) in ${work}"

# Resolve against the branch (only laravel-rust and what it pulls in move; the rest keeps the
# versions Cargo.lock pins).
log="$work/target-canary-update.log"
cargo "${patch[@]}" update -p laravel-rust 2>&1 | tee "$log"
if grep -q "was not used in the crate graph" "$log"; then
  echo "canary: the patch was not used: laravel-rust on ${branch} is not a 0.3 version" >&2
  exit 1
fi

sources="$(cargo "${patch[@]}" metadata --format-version 1 --locked |
  jq -r '.packages[] | select(.name == "laravel-rust") | "\(.version) \(.source)"')"
echo "canary: laravel-rust in the build: ${sources}"
if [[ "$(wc -l <<<"$sources")" -ne 1 || "$sources" != *"git+${git_url}"* ]]; then
  echo "canary: expected exactly one laravel-rust, from ${git_url}" >&2
  exit 1
fi

cargo "${patch[@]}" check --workspace --all-targets --all-features --locked
if [[ "$run_tests" == "1" ]]; then
  cargo "${patch[@]}" test --workspace --all-features --locked
fi
echo "canary: ok"

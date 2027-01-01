#!/usr/bin/env bash
# The CI pipeline without GitHub (docs/ci.md): the same commands, in the same order, on the
# toolchain from rust-toolchain.toml. Run it before every push; CI mirrors it.
#
#   scripts/check-all.sh            every required check
#   XK_SKIP_GITLEAKS=1 scripts/check-all.sh   when gitleaks is not installed locally
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$*"; }
need() { command -v "$1" >/dev/null || { echo "check-all: tool \`$1\` is missing ($2)" >&2; exit 1; }; }

need rustup "install rustup 1.28 or later"
need cargo "install rustup; rust-toolchain.toml selects 1.99"
need rg "install ripgrep"
need perl "install perl (check-agents)"
need cargo-deny "cargo install --locked cargo-deny"

cargo --version >/dev/null 2>&1 || rustup toolchain install
step fmt
cargo fmt --all --check
step clippy
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
step test
cargo test --workspace --locked
cargo test --workspace --all-features --locked
step redis
bash scripts/test-redis.sh
step cargo-deny
cargo deny check licenses bans sources
step check-spec
bash scripts/check-spec.sh
step scrub
bash scripts/check-scrub.sh
step license
bash scripts/check-license.sh
step links
bash scripts/check-links.sh
step agents
bash scripts/check-agents.sh
step package
bash scripts/check-package.sh
step trailers
if ! git rev-parse --verify -q origin/main >/dev/null; then
  echo "trailers: origin/main not found, skipped"
elif git log --format=%B origin/main..HEAD | grep -inE '^(co-authored-by|made-with|generated-with|claude-session):'; then
  echo "check-all: a commit not yet on origin/main carries an AI or co-author trailer" >&2
  exit 1
fi
if [ "${XK_SKIP_GITLEAKS:-}" != 1 ]; then
  need gitleaks "gitleaks 8.28.0, see docs/ci.md"
  [ "$(gitleaks version | sed 's/^v//')" = 8.28.0 ] || { echo "check-all: gitleaks 8.28.0 expected" >&2; exit 1; }
  step gitleaks
  gitleaks detect --source . --redact --exit-code 1
  gitleaks dir . --redact --exit-code 1
fi
printf '\ncheck-all: every check passed\n'

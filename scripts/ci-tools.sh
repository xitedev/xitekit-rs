#!/usr/bin/env bash
# Installs pinned tool binaries into a CI job container (docs/ci.md): each download is checked
# against its sha256 before it is unpacked. Usage: scripts/ci-tools.sh rg|jq|cargo-deny|gitleaks...
# Run inside the job's container only; it writes to $XK_TOOLS_DIR (default /usr/local/bin).
set -euo pipefail

dir="${XK_TOOLS_DIR:-/usr/local/bin}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Downloads $1 to $3 and stops the script unless its sha256 is $2 (no command substitution,
# which would drop `set -e`).
fetch() {
  curl -sSfL --retry 3 "$1" -o "$3" || exit 1
  echo "$2  $3" | sha256sum -c - >/dev/null || {
    echo "sha256 mismatch: $1" >&2
    exit 1
  }
}

for tool in "$@"; do
  case "$tool" in
    rg)
      file="$work/download"
      fetch https://github.com/BurntSushi/ripgrep/releases/download/14.1.1/ripgrep-14.1.1-x86_64-unknown-linux-musl.tar.gz \
        4cf9f2741e6c465ffdb7c26f38056a59e2a2544b51f7cc128ef28337eeae4d8e "$file"
      tar -xzf "$file" -C "$work" ripgrep-14.1.1-x86_64-unknown-linux-musl/rg
      install -m 0755 "$work/ripgrep-14.1.1-x86_64-unknown-linux-musl/rg" "$dir/rg"
      ;;
    jq)
      file="$work/download"
      fetch https://github.com/jqlang/jq/releases/download/jq-1.7.1/jq-linux-amd64 \
        5942c9b0934e510ee61eb3e30273f1b3fe2590df93933a93d7c58b81d19c8ff5 "$file"
      install -m 0755 "$file" "$dir/jq"
      ;;
    cargo-deny)
      file="$work/download"
      fetch https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz \
        f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c "$file"
      tar -xzf "$file" -C "$work" cargo-deny-0.22.3-x86_64-unknown-linux-musl/cargo-deny
      install -m 0755 "$work/cargo-deny-0.22.3-x86_64-unknown-linux-musl/cargo-deny" "$dir/cargo-deny"
      ;;
    gitleaks)
      file="$work/download"
      fetch https://github.com/gitleaks/gitleaks/releases/download/v8.28.0/gitleaks_8.28.0_linux_x64.tar.gz \
        a65b5253807a68ac0cafa4414031fd740aeb55f54fb7e55f386acb52e6a840eb "$file"
      tar -xzf "$file" -C "$work" gitleaks
      install -m 0755 "$work/gitleaks" "$dir/gitleaks"
      ;;
    *)
      echo "unknown tool: $tool" >&2
      exit 2
      ;;
  esac
  echo "installed $tool"
done

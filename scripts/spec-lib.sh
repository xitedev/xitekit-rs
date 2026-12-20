# Shared helpers for scripts/sync-spec.sh and scripts/check-spec.sh. Source, do not run.
#
# Every read goes through git plumbing at the locked commit (`git ls-tree`,
# `git cat-file`), so bytes come from the commit itself, never from a working
# tree with local edits.

SPEC_REPO_GIT="https://github.com/xitedev/xitekit-spec.git"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LOCK_PATH="$ROOT/spec.lock"
VENDOR_DIR="$ROOT/vendor/xitekit-spec"
# Paths copied from the spec. A directory takes every file below it.
VENDOR_PATHS=(SPEC_VERSION schema fixtures docs)

# lock_field NAME -> value of a top-level string field in spec.lock
lock_field() {
  sed -n "s/^[[:space:]]*\"$1\"[[:space:]]*:[[:space:]]*\"\\([^\"]*\\)\".*/\\1/p" "$LOCK_PATH" | head -n 1
}

# open_spec COMMIT [FROM] -> sets SPEC_DIR (and SPEC_TMP when cloned)
open_spec() {
  local commit="$1" from="${2:-}"
  SPEC_TMP=""
  if [[ -n "$from" ]]; then
    SPEC_DIR="$(cd "$from" && pwd)"
  else
    SPEC_TMP="$(mktemp -d)"
    SPEC_DIR="$SPEC_TMP"
    git clone --quiet --filter=blob:none --no-checkout "$SPEC_REPO_GIT" "$SPEC_DIR"
    git -C "$SPEC_DIR" checkout --quiet --detach "$commit"
  fi
  if ! SPEC_COMMIT="$(git -C "$SPEC_DIR" rev-parse --verify --quiet "${commit}^{commit}")"; then
    echo "xitekit-spec commit $commit not found in ${from:-$SPEC_REPO_GIT}" >&2
    close_spec
    exit 1
  fi
}

close_spec() {
  if [[ -n "${SPEC_TMP:-}" ]]; then
    rm -rf "$SPEC_TMP"
  fi
}

# spec_files PATH... -> sorted repo-relative blob paths at SPEC_COMMIT, one per line
spec_files() {
  git -C "$SPEC_DIR" ls-tree -r --name-only --full-tree "$SPEC_COMMIT" -- "$@" | LC_ALL=C sort
}

# spec_cat PATH -> blob bytes at SPEC_COMMIT
spec_cat() {
  git -C "$SPEC_DIR" cat-file blob "$SPEC_COMMIT:$1"
}

# schema_sha256 -> sha256 over schema/ files in sorted order:
#   name (without "schema/") NUL bytes NUL, for each file
schema_sha256() {
  local path
  {
    while IFS= read -r path; do
      printf '%s\0' "${path#schema/}"
      spec_cat "$path"
      printf '\0'
    done < <(spec_files schema)
  } | sha256sum | cut -d' ' -f1
}

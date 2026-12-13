#!/usr/bin/env bash
# Keeps the agent docs from going stale (docs/agents/commands.md):
# - every repository path named in AGENTS.md, llms.txt and docs/agents/*.md exists;
# - AGENTS.md stays within 200 lines, README.md within 120;
# - docs/agents/contract-map.md has one row per decision D35+ of the pinned spec, and no row
#   for a decision the pinned spec does not have.
#
#   bash scripts/check-agents.sh                        clone the public spec repository
#   bash scripts/check-agents.sh --from ../xitekit-spec  use a local checkout that has the commit
#   (or set XITEKIT_SPEC_DIR)
set -euo pipefail
source "$(dirname "$0")/spec-lib.sh"
cd "$ROOT"

from="${XITEKIT_SPEC_DIR:-}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --from) from="$2"; shift 2 ;;
    --from=*) from="${1#--from=}"; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

problems=()
map=docs/agents/contract-map.md
docs=(AGENTS.md llms.txt docs/agents/*.md)

lines=$(wc -l < AGENTS.md)
(( lines <= 200 )) || problems+=("AGENTS.md has $lines lines (at most 200)")
readme_lines=$(wc -l < README.md)
(( readme_lines <= 120 )) || problems+=("README.md has $readme_lines lines (at most 120): usage goes into docs/guide/")

# Backticked paths of this repository (the first word of a span, so `bash scripts/x.sh` checks
# the script). A path right after "xitekit-spec" or "xitekit-vue", also across a line break,
# names a file of that repository and is skipped. Fenced code blocks are left out. In the contract map, core/, adapter/ and
# demo/ abbreviate the crate and demo paths, and a bare *.schema.json is a vendored schema.
paths() {
  perl -0777 -ne '
    my $map = $ARGV =~ m{contract-map\.md$};
    s/^```.*?^```//gms;   # fenced blocks hold commands, not path references
    while (/(xitekit-(?:spec|vue)\S*\s+)?`([^`]+)`/g) {
      next if defined $1;
      my @words = grep { $_ ne "bash" } split " ", $2;
      next unless @words;
      my $p = $words[0];
      next if $p =~ /[<>*{}]|\.\.\./;
      if ($map && $p =~ s{^core/}{crates/xitekit-core/}) {}
      elsif ($map && $p =~ s{^adapter/}{crates/xitekit-laravel-rust/}) {}
      elsif ($map && $p =~ s{^demo/}{examples/demo/src/}) {}
      elsif ($p =~ m{^[a-z0-9-]+\.schema\.json$}) { $p = "vendor/xitekit-spec/schema/$p" }
      elsif ($p !~ m{^(?:crates|examples|scripts|docs|vendor|\.github)/}
             && $p !~ m{^(?:AGENTS\.md|README\.md|CHANGELOG\.md|CONTRIBUTING\.md|SECURITY\.md|LICENSE|llms\.txt|spec\.lock|deny\.toml|rust-toolchain\.toml|Cargo\.toml|Cargo\.lock)$}) { next }
      print "$ARGV\t$p\n";
    }
    # Raw links of this repository in llms.txt.
    while (m{https://raw\.githubusercontent\.com/xitedev/xitekit-rs/main/([^)\s]+)}g) {
      print "$ARGV\t$1\n";
    }
  ' "$@"
}
command -v perl >/dev/null || { echo "check-agents: perl is missing" >&2; exit 1; }
listed=$(paths "${docs[@]}")
[[ -n "$listed" ]] || { echo "check-agents: no paths found in ${docs[*]}" >&2; exit 1; }
while IFS=$'\t' read -r file path; do
  [[ -e "$path" ]] || problems+=("$file: \`$path\` does not exist")
done <<< "$listed"

open_spec "$(lock_field commit)" "$from"
trap close_spec EXIT
decided=$(spec_cat docs/decisions.md | sed -nE 's/^### D([0-9]+)\. .*/\1/p' | awk '$1 >= 35' | sort -n)
mapped=$(sed -nE 's/^\| D([0-9]+) \|.*/\1/p' "$map" | sort -n)
for d in $(comm -23 <(echo "$decided" | sort) <(echo "$mapped" | sort) | sort -n); do
  problems+=("$map: no row for D$d")
done
for d in $(comm -13 <(echo "$decided" | sort) <(echo "$mapped" | sort) | sort -n); do
  problems+=("$map: D$d is not a decision of the pinned spec")
done
dupes=$(echo "$mapped" | uniq -d)
[[ -z "$dupes" ]] || problems+=("$map: duplicate rows for D$(echo $dupes | sed 's/ /, D/g')")

if (( ${#problems[@]} )); then
  printf '%s\n' "${problems[@]}" >&2
  exit 1
fi
echo "agent docs: paths exist, contract map covers D35-D$(echo "$decided" | tail -n 1)"

#!/usr/bin/env bash
# Relative Markdown links in the repo's own docs point at files that exist.
set -euo pipefail
cd "$(dirname "$0")/.."
status=0
while IFS= read -r file; do
  dir=$(dirname "$file")
  # [text](target) where target is relative: no scheme, no leading `#` or `/`.
  while IFS= read -r target; do
    path=${target%%#*}
    [ -z "$path" ] && continue
    if [ ! -e "$dir/$path" ]; then
      echo "$file: broken link to $target" >&2
      status=1
    fi
  done < <(grep -oE '\]\([^)#:/][^):]*\)' "$file" | sed -E 's/^\]\((.*)\)$/\1/' | sed -E 's/ .*$//')
done < <(git ls-files '*.md' ':!vendor/**')
[ "$status" = 0 ] && echo "Markdown links resolve"
exit "$status"

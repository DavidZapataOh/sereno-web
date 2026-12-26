#!/usr/bin/env bash
# Validates the ADRs in a directory against the repository's MADR 4 profile.
# Usage: check.sh [dir]   (default: the directory this script lives in)
set -euo pipefail

dir="${1:-$(cd "$(dirname "$0")" && pwd)}"
failed=0

fail() {
  echo "$1: $2"
  failed=1
}

# Lines of the section introduced by heading "$2", up to the next heading of any level.
section() {
  awk -v h="$2" '
    $0 == h { inside = 1; next }
    inside && /^#+ / { exit }
    inside { print }
  ' "$1"
}

items() {
  grep -E '^[[:space:]]*([*+-]|[0-9]+\.) +[^[:space:]]' || true
}

check_adr() {
  local file="$1" name front status body
  name="$(basename "$file")"

  front="$(awk 'NR == 1 && $0 != "---" { exit } NR > 1 && $0 == "---" { exit } NR > 1 { print }' "$file")"
  status="$(sed -nE 's/^status: *([a-z]+) *$/\1/p' <<<"$front")"
  if ! grep -Eq '^status: *(proposed|accepted|superseded) *$' <<<"$front" ||
    ! grep -Eq '^date: *[0-9]{4}-[0-9]{2}-[0-9]{2} *$' <<<"$front"; then
    fail "$name" front-matter
  fi

  local heading
  for heading in \
    '## Context and Problem Statement' '## Considered Options' '## Decision Outcome' \
    '### Consequences' '### Confirmation' '## Cost' '## Upgrade Triggers' '## More Information'; do
    grep -Fxq "$heading" "$file" || {
      fail "$name" sections
      break
    }
  done

  [ "$(section "$file" '## Considered Options' | items | wc -l)" -ge 2 ] || fail "$name" options

  local cost users
  cost="$(section "$file" '## Cost')"
  for users in 0 1,000 5,000; do
    grep -Eq "^\|[[:space:]]*${users}([[:space:]][^|]*)?\|" <<<"$cost" || {
      fail "$name" cost
      break
    }
  done

  section "$file" '## Upgrade Triggers' | items |
    grep -Eq '[0-9]|^[[:space:]]*([*+-]|[0-9]+\.) +None: ' || fail "$name" triggers

  grep -Eq 'https://[^[:space:]]+[[:space:]]*\(accessed [0-9]{4}-[0-9]{2}-[0-9]{2}\)' "$file" || fail "$name" sources

  body="$(sed -E 's#https?://[^[:space:])]+##g' "$file")"
  grep -Eiq 'sprint|(^|[^0-9])[0-9]{2}/[0-9]{2}([^0-9]|$)' <<<"$body" && fail "$name" internal-reference

  if [ "$status" = accepted ] && grep -Fq '[VERIFY]' "$file"; then
    fail "$name" verify-in-accepted
  fi

  grep -Fq "$name" "$dir/README.md" 2>/dev/null || fail "$name" index
}

shopt -s nullglob
for file in "$dir"/[0-9][0-9][0-9][0-9]-*.md; do
  check_adr "$file"
done

exit "$failed"

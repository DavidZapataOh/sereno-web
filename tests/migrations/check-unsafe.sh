#!/usr/bin/env bash
# Every file in tests/migrations/unsafe must make squawk fail with the rule its name stands for, so a
# change to .squawk.toml or a squawk upgrade that stops catching one of them fails here.
# Usage: check-unsafe.sh
set -euo pipefail

cd "$(dirname "$0")"

declare -A rule=(
  [add_not_null_without_default]=adding-required-field
  [create_index_blocking]=require-concurrent-index-creation
  [alter_column_type]=changing-column-type
  [add_foreign_key_validating]=adding-foreign-key-constraint
)

status=0
for file in unsafe/*.sql; do
  name=$(basename "$file" .sql)
  [ -n "${rule[$name]:-}" ] || { echo "no rule expected for $file" >&2; status=1; continue; }
  if report=$(squawk --reporter json --config ../../.squawk.toml "$file"); then
    echo "squawk accepted $file" >&2
    status=1
  elif ! grep -q "\"rule_name\": *\"${rule[$name]}\"" <<<"$report"; then
    echo "squawk did not report ${rule[$name]} for $file" >&2
    status=1
  else
    echo "$file: ${rule[$name]}"
  fi
done
exit "$status"

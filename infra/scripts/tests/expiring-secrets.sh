#!/usr/bin/env bash
# Runs expiring-secrets.sh against a saved list-secrets output and generated variations of it.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../expiring-secrets.sh"
fixture="$PWD/fixtures/list-secrets.json"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

export NOW=2026-11-17

passed=0
failed=0

report() {
  if [ "$1" = ok ]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: $2"
  fi
}

# run <file> <args...>: the file on stdin, as in `aws secretsmanager list-secrets | expiring-secrets.sh 14`.
run() {
  local input="$1"
  shift
  out="$(bash "$script" "$@" <"$input" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and output [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

# secret <name> <expires-at|-> [rotation]: one entry of SecretList; "-" leaves the tag out.
secret() {
  jq -n --arg name "$1" --arg expires "$2" --arg rotation "${3:-}" '
    {Name: $name, Tags: ([{Key: "component", Value: "secrets"}]
      + (if $expires == "-" then [] else [{Key: "expires-at", Value: $expires}] end))}
    + (if $rotation == "" then {} else {RotationEnabled: ($rotation == "true")} end)'
}

list() {
  jq -s '{SecretList: .}' >"$work/list.json"
}

run "$fixture" 14
expect 1 "sereno/prod/grafana/tokens 2026-11-25
sereno/prod/temporal/codec-key missing" \
  "due within 14 days and untagged manual secrets, not later, rotating or never-expiring ones"

jq '.SecretList |= map(select(.Name != "sereno/prod/grafana/tokens" and .Name != "sereno/prod/temporal/codec-key"))' \
  "$fixture" >"$work/clean.json"
run "$work/clean.json" 14
expect 0 "" "nothing due"

run "$fixture" 7
expect 1 "sereno/prod/temporal/codec-key missing" "the window is the argument"

{
  secret sereno/prod/a/past 2026-11-01
  secret sereno/prod/a/today 2026-11-17
  secret sereno/prod/a/last-day 2026-12-01
  secret sereno/prod/a/day-after 2026-12-02
  secret sereno/prod/a/not-a-date soon
  secret sereno/prod/a/rotation-off - false
  secret sereno/prod/a/rotating - true
} | list
run "$work/list.json" 14
expect 1 "sereno/prod/a/past 2026-11-01
sereno/prod/a/today 2026-11-17
sereno/prod/a/last-day 2026-12-01
sereno/prod/a/not-a-date soon
sereno/prod/a/rotation-off missing" \
  "expired, boundary, unreadable and rotation-disabled secrets"

jq -n '{SecretList: []}' >"$work/empty.json"
run "$work/empty.json" 14
expect 0 "" "an account without secrets"

# Errors must not look like "found": a broken pipe from the CLI would otherwise read as an alert.
printf 'not json' >"$work/bad.json"
run "$work/bad.json" 14
expect 2 "" "input that is not JSON"

printf '{}' >"$work/bad.json"
run "$work/bad.json" 14
expect 2 "" "JSON that is not a list-secrets output"

run /dev/null 14
expect 2 "" "empty input"

run "$fixture"
expect 2 "" "without arguments"

run "$fixture" two
expect 2 "" "days that are not a number"

NOW=17-11-2026 run "$fixture" 14
expect 2 "" "NOW that is not a date"

# Without NOW the window starts today: a date long past is listed, one far ahead is not.
{
  secret sereno/prod/b/long-past 2000-01-01
  secret sereno/prod/b/far-ahead 2999-01-01
} | list
unset NOW
run "$work/list.json" 14
expect 1 "sereno/prod/b/long-past 2000-01-01" "today by default"

echo "$passed passed"
[ "$failed" -eq 0 ]

#!/usr/bin/env bash
# Runs staging-hours.sh against saved ledgers and generated variations of them.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../staging-hours.sh"
fixtures="$PWD/fixtures"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

export NOW=2026-11-17T12:00:00Z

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

run() {
  out="$(bash "$script" "$@" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and output [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

run "$fixtures/staging-ledger-38h.jsonl" 2026-11 4
expect 1 38 "38 hours used and 4 more requested passes the 40-hour budget"

run "$fixtures/staging-ledger-30h.jsonl" 2026-11 4
expect 0 30 "30 hours used and 4 more requested fits"

run "$fixtures/staging-ledger-38h.jsonl" 2026-10 4
expect 0 8 "each month counts only its own sessions"

run "$fixtures/staging-ledger-open.jsonl" 2026-11 4
expect 0 10.5 "an open session counts until NOW"

run "$fixtures/staging-ledger-month-boundary.jsonl" 2026-11
expect 0 2 "a session across months counts in November only from midnight"

run "$fixtures/staging-ledger-month-boundary.jsonl" 2026-10
expect 0 2 "and in October only until midnight"

run "$fixtures/staging-ledger-38h.jsonl" 2026-11 2
expect 0 38 "reaching exactly 40 hours fits"

run "$fixtures/staging-ledger-38h.jsonl" 2026-11
expect 0 38 "without a request only the total is checked"

: >"$work/empty.jsonl"
run "$work/empty.jsonl" 2026-11 8
expect 0 0 "an empty ledger"

printf '%s\n' '{"up":"2026-11-01T00:00:00Z","down":"2026-11-02T17:00:00Z"}' >"$work/over.jsonl"
run "$work/over.jsonl" 2026-11
expect 1 41 "a month already past the budget fails even without a request"

# Errors must not read as "within budget".
run "$work/missing.jsonl" 2026-11 4
expect 2 "" "a ledger that does not exist"

printf 'not json\n' >"$work/bad.jsonl"
run "$work/bad.jsonl" 2026-11 4
expect 2 "" "a line that is not JSON"

printf '%s\n' '{"up":"yesterday","down":null}' >"$work/bad.jsonl"
run "$work/bad.jsonl" 2026-11 4
expect 2 "" "an up that is not an ISO 8601 UTC time"

printf '%s\n' '{"down":"2026-11-02T17:00:00Z"}' >"$work/bad.jsonl"
run "$work/bad.jsonl" 2026-11 4
expect 2 "" "a line without up"

run "$fixtures/staging-ledger-30h.jsonl" 11-2026 4
expect 2 "" "a month that is not YYYY-MM"

run "$fixtures/staging-ledger-30h.jsonl" 2026-11 four
expect 2 "" "requested hours that are not a number"

run "$fixtures/staging-ledger-30h.jsonl"
expect 2 "" "without a month"

NOW=17-11-2026 run "$fixtures/staging-ledger-open.jsonl" 2026-11 4
expect 2 "" "NOW that is not an ISO 8601 UTC time"

echo "$passed passed"
[ "$failed" -eq 0 ]

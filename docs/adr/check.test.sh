#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")"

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

expect_pass() {
  if out="$(bash check.sh "$1" 2>&1)"; then report ok; else report no "$1 should pass, got: $out"; fi
}

expect_fail() {
  local out
  out="$(bash check.sh "$1" 2>&1)" && { report no "$1 should fail"; return; }
  if [ "$out" = "$2" ]; then report ok; else report no "$1 expected '$2', got: $out"; fi
}

expect_pass tests/fixtures/valid
expect_fail tests/fixtures/missing-front-matter "0001-example.md: front-matter"
expect_fail tests/fixtures/missing-section "0001-example.md: sections"
expect_fail tests/fixtures/one-option "0001-example.md: options"
expect_fail tests/fixtures/missing-cost "0001-example.md: cost"
expect_fail tests/fixtures/missing-triggers "0001-example.md: triggers"
expect_fail tests/fixtures/undated-source "0001-example.md: sources"
expect_fail tests/fixtures/internal-reference "0001-example.md: internal-reference"
expect_fail tests/fixtures/verify-in-accepted "0001-example.md: verify-in-accepted"
expect_fail tests/fixtures/unindexed "0001-example.md: index"

echo "$passed passed"
[ "$failed" -eq 0 ]

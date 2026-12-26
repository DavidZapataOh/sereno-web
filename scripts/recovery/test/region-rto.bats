#!/usr/bin/env bats
# The regional recovery verdict (jq/region-rto.jq) over the timeline region-drill.sh records.

bats_require_minimum_version 1.5.0

setup() {
  filter="$BATS_TEST_DIRNAME/../jq/region-rto.jq"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
}

@test "a recovery in 5400 s passes and reports its RTO" {
  run --separate-stderr jq -ec -f "$filter" "$fixtures/drill-5400s.json"
  [ "$status" -eq 0 ]
  [ "$(jq -r '.passed, .rto_seconds, .budget_seconds' <<<"$output" | paste -sd' ' -)" = "true 5400 14400" ]
}

@test "exactly 14400 s is within the budget" {
  run jq -e -f "$filter" "$fixtures/drill-14400s.json"
  [ "$status" -eq 0 ]
}

@test "region drill fails over 14400 s end to end" {
  run jq -e -f "$filter" "$fixtures/drill-14500s.json"
  [ "$status" -eq 1 ]
}

@test "a failed drill still reports its measurement and the reason" {
  run --separate-stderr jq -e -f "$filter" "$fixtures/drill-14500s.json"
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  [ "$(jq -r '.passed, .rto_seconds' <<<"$stderr" | paste -sd' ' -)" = "false 14500" ]
  jq -e '.failures == ["recovered in 14500 s, more than 14400 s"]' <<<"$stderr" >/dev/null
}

@test "a recovery that never served fails" {
  run --separate-stderr jq -e -f "$filter" "$fixtures/drill-never-served.json"
  [ "$status" -eq 1 ]
  jq -e '.rto_seconds == null and (.failures | index("the API never answered from the recovery region"))' <<<"$stderr" >/dev/null
}

@test "an answer stamped before the loss is no recovery" {
  run --separate-stderr jq -e -f "$filter" "$fixtures/drill-served-before-loss.json"
  [ "$status" -eq 1 ]
  jq -e '.failures | index("the API answered before the region was lost: the timeline is wrong")' <<<"$stderr" >/dev/null
}

@test "the budget can be given, in seconds" {
  run jq -e --argjson budget_seconds 3600 -f "$filter" "$fixtures/drill-5400s.json"
  [ "$status" -eq 1 ]
}

@test "the recovery point's age is reported as the data the region loss cost" {
  run --separate-stderr jq -ec -f "$filter" "$fixtures/drill-5400s.json"
  [ "$(jq -r .rpo_seconds <<<"$output")" = 300 ]
}

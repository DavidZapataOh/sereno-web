#!/usr/bin/env bats
# The guard region-drill.sh puts between a saved plan of the recovery root and its apply (jq/plan-guard.jq), over
# `terraform show -json` of the plan.

bats_require_minimum_version 1.5.0

setup() {
  filter="$BATS_TEST_DIRNAME/../jq/plan-guard.jq"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
}

@test "a recovery plan that creates, imports and updates in place passes" {
  run --separate-stderr jq -ec --arg mode apply --arg state "" -f "$filter" "$fixtures/plan-create.json"
  [ "$status" -eq 0 ]
  jq -e '.passed and .failures == []' <<<"$output"
}

@test "a recovery plan that replaces a resource is refused and names it" {
  run --separate-stderr jq -e --arg mode apply --arg state "" -f "$filter" "$fixtures/plan-replace.json"
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  jq -e '(.passed | not) and (.failures | length) == 1 and (.failures[0] | contains("module.database.aws_db_instance.this"))' <<<"$stderr"
}

@test "a recovery plan that deletes a resource is refused" {
  run jq -e --arg mode apply --arg state "" -f "$filter" "$fixtures/plan-delete.json"
  [ "$status" -eq 1 ]
}

@test "a destroy plan of exactly the recovery state's resources passes, data sources aside" {
  run --separate-stderr jq -ec --arg mode destroy --rawfile state "$fixtures/state-recovery.txt" -f "$filter" "$fixtures/plan-destroy.json"
  [ "$status" -eq 0 ]
  jq -e '.passed' <<<"$output"
}

@test "a destroy plan that deletes something outside the recovery state is refused" {
  state="$(grep -v aws_vpc "$fixtures/state-recovery.txt")"
  run --separate-stderr jq -e --arg mode destroy --arg state "$state" -f "$filter" "$fixtures/plan-destroy.json"
  [ "$status" -eq 1 ]
  jq -e '.failures == ["module.network.aws_vpc.this is not in the recovery state"]' <<<"$stderr"
}

@test "a destroy plan that leaves a resource of the recovery state is refused" {
  state="$(cat "$fixtures/state-recovery.txt"; echo 'module.host.aws_eip.this')"
  run --separate-stderr jq -e --arg mode destroy --arg state "$state" -f "$filter" "$fixtures/plan-destroy.json"
  [ "$status" -eq 1 ]
  jq -e '.failures == ["module.host.aws_eip.this is in the recovery state but the plan does not delete it"]' <<<"$stderr"
}

@test "a destroy plan that does anything but delete is refused" {
  run --separate-stderr jq -e --arg mode destroy --rawfile state "$fixtures/state-recovery.txt" -f "$filter" "$fixtures/plan-create.json"
  [ "$status" -eq 1 ]
  jq -e '.failures | any(contains("module.network.aws_vpc.this would be create"))' <<<"$stderr"
}

@test "an unknown mode is refused" {
  run jq -e --arg mode plan --arg state "" -f "$filter" "$fixtures/plan-create.json"
  [ "$status" -eq 1 ]
}

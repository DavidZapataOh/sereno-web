#!/usr/bin/env bash
# Runs guard-destructive.sh against saved plans and against one generated plan per guarded type.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../guard-destructive.sh"
fixtures="$PWD/fixtures"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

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
  out="$(bash "$script" "$@" 2>&1)"
  status=$?
}

# run_stdin <file>: the plan on stdin, as in `terraform show -json tfplan | guard-destructive.sh -`.
run_stdin() {
  out="$(bash "$script" - <"$1" 2>&1)"
  status=$?
}

expect_status() {
  if [ "$status" -eq "$1" ]; then report ok; else report no "$2: expected exit $1, got $status ($out)"; fi
}

expect_output() {
  case "$out" in
    *"$1"*) report ok ;;
    *) report no "$2: output lacks '$1': $out" ;;
  esac
}

# plan <type> <actions as a JSON array>: a plan with one change of that type.
plan() {
  jq -n --arg type "$1" --argjson actions "$2" '{
    format_version: "1.2",
    resource_changes: [{
      address: ("module.platform.module.x[0]." + $type + ".this"),
      mode: "managed",
      type: $type,
      name: "this",
      change: {actions: $actions}
    }]
  }' >"$work/plan.json"
}

run "$fixtures/plan-replace-db.json"
expect_status 1 "database replacement"
expect_output 'module.platform.module.database[0].aws_db_instance.this' "database replacement"
case "$out" in
  *aws_ssm_parameter*) report no "the guard must name only guarded resources: $out" ;;
  *) report ok ;;
esac

run "$fixtures/plan-safe.json"
expect_status 0 "updates, replacements of unguarded types and data reads"

for type in aws_db_instance aws_kms_key aws_kms_replica_key aws_dynamodb_table aws_s3_bucket aws_eip \
  aws_secretsmanager_secret sentry_project temporalcloud_namespace temporalcloud_service_account \
  aws_backup_vault aws_backup_vault_lock_configuration; do
  for actions in '["delete"]' '["delete","create"]' '["create","delete"]'; do
    plan "$type" "$actions"
    run "$work/plan.json"
    expect_status 1 "$type $actions"
    expect_output "module.platform.module.x[0].$type.this" "$type $actions"
  done
  plan "$type" '["update"]'
  run "$work/plan.json"
  expect_status 0 "$type update"
done

# A removed block with destroy = false leaves the object in place.
plan aws_db_instance '["forget"]'
run "$work/plan.json"
expect_status 0 "forget"

# A deposed object left by a failed create_before_destroy is deleted on the next apply.
jq '.resource_changes[0].deposed = "a1b2c3d4"' "$fixtures/plan-safe.json" >"$work/deposed.json"
jq '.resource_changes[0].change.actions = ["delete"]' "$work/deposed.json" >"$work/plan.json"
run "$work/plan.json"
expect_status 1 "deposed database"
expect_output 'module.platform.module.database[0].aws_db_instance.this (deposed a1b2c3d4)' "deposed database"

run_stdin "$fixtures/plan-replace-db.json"
expect_status 1 "database replacement on stdin"
expect_output 'module.platform.module.database[0].aws_db_instance.this' "database replacement on stdin"

run_stdin "$fixtures/plan-safe.json"
expect_status 0 "safe plan on stdin"

run_stdin /dev/null
if [ "$status" -ne 0 ]; then report ok; else report no "empty stdin must fail"; fi

printf '{}' >"$work/plan.json"
run_stdin "$work/plan.json"
if [ "$status" -ne 0 ]; then report ok; else report no "JSON that is not a plan must fail"; fi

jq -n '{format_version: "1.2"}' >"$work/plan.json"
run "$work/plan.json"
expect_status 0 "plan without changes"

run "$work/missing.json"
if [ "$status" -ne 0 ]; then report ok; else report no "a missing plan must fail"; fi

printf 'not json' >"$work/plan.json"
run "$work/plan.json"
if [ "$status" -ne 0 ]; then report ok; else report no "an unreadable plan must fail"; fi

run
expect_status 2 "without arguments"

run ""
expect_status 2 "empty argument"

echo "$passed passed"
[ "$failed" -eq 0 ]

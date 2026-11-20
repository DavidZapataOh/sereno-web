#!/usr/bin/env bats
# backup-checks.yml's job run as a runner would (scripts/deploy/test/run-job.rb) against the fake AWS Backup
# (fake-backup.bash), and the limits and permissions the workflow promises, read from the YAML.

bats_require_minimum_version 1.5.0

setup() {
  load fake-backup
  fake_backup
  workflow="$BATS_TEST_DIRNAME/../../../.github/workflows/backup-checks.yml"
  export RUNNER_TEMP="$BATS_TEST_TMPDIR/runner" GITHUB_STEP_SUMMARY="$BATS_TEST_TMPDIR/summary"
  mkdir -p "$RUNNER_TEMP"
  : >"$GITHUB_STEP_SUMMARY"
  old=arn:aws:backup:us-east-2:111111111111:recovery-point:00000000-0000-0000-0000-000000000001
  new=arn:aws:backup:us-east-2:111111111111:recovery-point:00000000-0000-0000-0000-000000000002
  export FAKE_POINTS="[
    {\"RecoveryPointArn\": \"$old\", \"Status\": \"COMPLETED\", \"CreationDate\": \"2026-11-18T08:05:00.000000+00:00\"},
    {\"RecoveryPointArn\": \"$new\", \"Status\": \"COMPLETED\", \"CreationDate\": \"2026-11-19T08:05:00.000000+00:00\"},
    {\"RecoveryPointArn\": \"arn:aws:backup:us-east-2:111111111111:recovery-point:00000000-0000-0000-0000-000000000003\", \"Status\": \"CREATING\", \"CreationDate\": \"2026-11-20T08:05:00.000000+00:00\"}
  ]"
}

check_vault() {
  jq -n '{matrix: {vault: "sereno-prod-recovery", region: "us-east-2"}, vars: {AWS_ACCOUNT_ID_PROD: "111111111111", PROD_ENABLE_APPROVED: "true"}}' \
    >"$BATS_TEST_TMPDIR/context.json"
  run --separate-stderr ruby "$BATS_TEST_DIRNAME/../../deploy/test/run-job.rb" "$workflow" immutable \
    "$BATS_TEST_TMPDIR/context.json" "$BATS_TEST_TMPDIR/workspace"
  echo "$stderr" >"$BATS_TEST_TMPDIR/log"
}

outcome() { jq -r --arg step "$1" '.[$step]' <<<"$output"; }
yaml() { ruby -ryaml -e "w = YAML.load_file(ARGV[0]); puts($1)" "$workflow"; }

@test "workflow: the newest completed recovery point is the one it tries to delete" {
  check_vault

  [ "$status" -eq 0 ] && [ "$(outcome 'Try to delete it')" = success ]
  grep -qF "aws backup delete-recovery-point --backup-vault-name sereno-prod-recovery --recovery-point-arn $new --region us-east-2" "$CALLS"
  [ "$(deletions)" -eq 1 ]
  grep -qF "sereno-prod-recovery refused to delete $new" "$GITHUB_STEP_SUMMARY"
}

@test "workflow: a deletion that goes through fails the job" {
  export FAKE_DELETE=deleted

  check_vault

  [ "$(outcome 'Try to delete it')" = failure ]
}

@test "workflow: during the grace days it asks nothing and passes with a notice" {
  export FAKE_LOCK_DATE="$(($(date +%s) + 86400))"

  check_vault

  [ "$(outcome 'Try to delete it')" = success ]
  [ "$(deletions)" -eq 0 ]
  grep -qF '::notice::sereno-prod-recovery is still in its lock' "$BATS_TEST_TMPDIR/log"
}

@test "workflow: an unlocked vault fails the job without asking" {
  export FAKE_LOCKED=false

  check_vault

  [ "$(outcome 'Try to delete it')" = failure ]
  [ "$(deletions)" -eq 0 ]
}

@test "workflow: an empty vault fails the job" {
  export FAKE_POINTS='[]'

  check_vault

  [ "$(outcome point)" = failure ] && [ "$(outcome 'Try to delete it')" = skipped ]
}

@test "workflow: run by hand only, while prod is enabled, as the prod administrator, on both vaults" {
  [ "$(yaml 'w.fetch(true).keys.join(",")')" = workflow_dispatch ]
  [ "$(yaml 'w["jobs"]["immutable"]["if"]')" = "vars.PROD_ENABLE_APPROVED == 'true'" ]
  [ "$(yaml 'w["jobs"]["immutable"]["steps"].map { |s| s.dig("with", "role-to-assume") }.compact.join')" = 'arn:aws:iam::${{ vars.AWS_ACCOUNT_ID_PROD }}:role/github-terraform-apply' ]
  [ "$(yaml 'w["jobs"]["immutable"]["strategy"]["matrix"]["include"].map { |i| "#{i["vault"]}@#{i["region"]}" }.join(" ")')" = "sereno-prod@us-east-1 sereno-prod-recovery@us-east-2" ]
  [ "$(yaml 'w["permissions"].to_a.inspect')" = "[]" ]
  [ "$(yaml 'w["jobs"]["immutable"]["permissions"].to_a.sort.inspect')" = '[["contents", "read"], ["id-token", "write"]]' ]
}

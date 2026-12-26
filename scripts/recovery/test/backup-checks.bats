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
  rp=arn:aws:backup:us-east-2:111111111111:recovery-point
  old_db=arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-00000000-0000-0000-0000-000000000001
  new_db=arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-00000000-0000-0000-0000-000000000002
  old_table=$rp:00000000-0000-0000-0000-000000000003
  new_table=$rp:00000000-0000-0000-0000-000000000004
  export FAKE_POINTS
  FAKE_POINTS="$(jq -n --arg od "$old_db" --arg nd "$new_db" --arg ot "$old_table" --arg nt "$new_table" --arg rp "$rp" '[
    {RecoveryPointArn: $od, ResourceType: "RDS", Status: "COMPLETED", CreationDate: "2026-11-18T05:05:00.000000+00:00"},
    {RecoveryPointArn: $nd, ResourceType: "RDS", Status: "COMPLETED", CreationDate: "2026-11-19T05:05:00.000000+00:00"},
    {RecoveryPointArn: $ot, ResourceType: "DynamoDB", Status: "COMPLETED", CreationDate: "2026-11-18T05:06:00.000000+00:00"},
    {RecoveryPointArn: $nt, ResourceType: "DynamoDB", Status: "COMPLETED", CreationDate: "2026-11-19T05:06:00.000000+00:00"},
    {RecoveryPointArn: ($rp + ":00000000-0000-0000-0000-000000000005"), ResourceType: "DynamoDB", Status: "CREATING", CreationDate: "2026-11-20T05:06:00.000000+00:00"}
  ]')"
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

@test "workflow: it tries to delete the newest completed recovery point of the database and of the table" {
  check_vault

  [ "$status" -eq 0 ] && [ "$(outcome 'Try to delete them')" = success ]
  [ "$(deletions)" -eq 2 ]
  grep -qF -- "--recovery-point-arn $new_db --region us-east-2" "$CALLS"
  grep -qF -- "--recovery-point-arn $new_table --region us-east-2" "$CALLS"
  grep -qF "sereno-prod-recovery refused to delete $new_db" "$GITHUB_STEP_SUMMARY"
  grep -qF "sereno-prod-recovery refused to delete $new_table" "$GITHUB_STEP_SUMMARY"
  grep -qF 'AWS answered: An error occurred (InvalidRequestException)' "$GITHUB_STEP_SUMMARY"
}

@test "workflow: a vault without a backup of the table fails the job" {
  export FAKE_POINTS="$(jq '[.[] | select(.ResourceType == "RDS")]' <<<"$FAKE_POINTS")"

  check_vault

  [ "$(outcome points)" = failure ] && [ "$(outcome 'Try to delete them')" = skipped ]
  [ "$(deletions)" -eq 0 ]
}

@test "workflow: a refusal that does not name the lock is in the summary and fails the job" {
  export FAKE_DELETE=AccessDeniedException FAKE_DELETE_MESSAGE="User is not authorized to perform: backup:DeleteRecoveryPoint"

  check_vault

  [ "$(outcome 'Try to delete them')" = failure ]
  grep -qF 'not authorized' "$GITHUB_STEP_SUMMARY"
  grep -qF 'does not name the vault lock' "$GITHUB_STEP_SUMMARY"
}

@test "workflow: a deletion that goes through fails the job" {
  export FAKE_DELETE=deleted

  check_vault

  [ "$(outcome 'Try to delete them')" = failure ]
}

@test "workflow: during the grace days it asks nothing and passes with a notice" {
  export FAKE_LOCK_DATE="$(($(date +%s) + 86400))"

  check_vault

  [ "$(outcome 'Try to delete them')" = success ]
  [ "$(deletions)" -eq 0 ]
  grep -qF '::notice::sereno-prod-recovery is still in its lock' "$BATS_TEST_TMPDIR/log"
}

@test "workflow: an unlocked vault fails the job without asking" {
  export FAKE_LOCKED=false

  check_vault

  [ "$(outcome 'Try to delete them')" = failure ]
  [ "$(deletions)" -eq 0 ]
}

@test "workflow: an empty vault fails the job" {
  export FAKE_POINTS='[]'

  check_vault

  [ "$(outcome points)" = failure ] && [ "$(outcome 'Try to delete them')" = skipped ]
}

@test "workflow: run by hand only, while prod is enabled, as the prod administrator, on both vaults" {
  [ "$(yaml 'w.fetch(true).keys.join(",")')" = workflow_dispatch ]
  [ "$(yaml 'w["jobs"]["immutable"]["if"]')" = "vars.PROD_ENABLE_APPROVED == 'true'" ]
  [ "$(yaml 'w["jobs"]["immutable"]["steps"].map { |s| s.dig("with", "role-to-assume") }.compact.join')" = 'arn:aws:iam::${{ vars.AWS_ACCOUNT_ID_PROD }}:role/github-terraform-apply' ]
  [ "$(yaml 'w["jobs"]["immutable"]["strategy"]["matrix"]["include"].map { |i| "#{i["vault"]}@#{i["region"]}" }.join(" ")')" = "sereno-prod@us-east-1 sereno-prod-recovery@us-east-2" ]
  [ "$(yaml 'w["permissions"].to_a.inspect')" = "[]" ]
  [ "$(yaml 'w["jobs"]["immutable"]["permissions"].to_a.sort.inspect')" = '[["contents", "read"], ["id-token", "write"]]' ]
}

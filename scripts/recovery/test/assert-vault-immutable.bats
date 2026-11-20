#!/usr/bin/env bats
# assert-vault-immutable.sh against a fake AWS CLI: it passes only when AWS refuses to delete the recovery point,
# and never asks to delete one from a vault that is not locked.

bats_require_minimum_version 1.5.0

setup() {
  load fake-backup
  fake_backup
  script="$BATS_TEST_DIRNAME/../assert-vault-immutable.sh"
  point=arn:aws:backup:us-east-2:111111111111:recovery-point:0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0
}

assert_vault() { run --separate-stderr "$script" "$@"; }

@test "a locked vault that refuses the deletion is immutable" {
  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 0 ]
  [ "$(deletions)" -eq 1 ]
  grep -qF "aws backup delete-recovery-point --backup-vault-name sereno-prod-recovery --recovery-point-arn $point --region us-east-2" "$CALLS"
  [[ "$output" == *"AWS answered: An error occurred (InvalidRequestException)"*"(Backup vault configured with Lock)"* ]]
  [[ "$output" == *"sereno-prod-recovery refused to delete $point."* ]]
}

@test "the message AWS documents for a locked vault is a refusal" {
  export FAKE_DELETE_MESSAGE="RecoveryPoint cannot be deleted or updated (Backup vault configured with Lock)"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 0 ]
  [[ "$output" == *"sereno-prod-recovery refused to delete $point."* ]]
}

@test "other wording that names the vault lock is a refusal" {
  export FAKE_DELETE_MESSAGE="Recovery point cannot be deleted: the backup vault is locked by AWS Backup Vault Lock"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 0 ]
}

@test "an access denial that names the vault lock is a refusal" {
  export FAKE_DELETE=AccessDeniedException

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 0 ]
}

@test "an access denial that does not name the vault lock is a failure" {
  export FAKE_DELETE=AccessDeniedException FAKE_DELETE_MESSAGE="User is not authorized to perform: backup:DeleteRecoveryPoint"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [[ "$output" == *"not authorized"* ]]
}

@test "an invalid request that does not name the vault lock is a failure" {
  export FAKE_DELETE_MESSAGE="Recovery point ARN is not valid"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [[ "$output" == *"not valid"* ]]
}

@test "a deletion that goes through fails loudly" {
  export FAKE_DELETE=deleted

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [[ "$stderr" == *"was deleted"* ]]
}

@test "any other error is a failure, not a refusal" {
  export FAKE_DELETE=ThrottlingException

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [[ "$output" == *ThrottlingException* ]]
}

@test "a refusal that still removes the point is a failure" {
  export FAKE_STATUS_AFTER=DELETING

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [ "$(deletions)" -eq 1 ]
  [[ "$stderr" == *DELETING* ]]
}

@test "an unlocked vault is never asked to delete anything" {
  export FAKE_LOCKED=false

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 4 ]
  [ "$(deletions)" -eq 0 ]
}

@test "a governance-mode lock, which has no lock date, is not immutable" {
  export FAKE_LOCK_DATE=""

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 4 ]
  [ "$(deletions)" -eq 0 ]
}

@test "during the lock's grace days nothing is asked" {
  export FAKE_LOCK_DATE="$(($(date +%s) + 86400))"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 3 ]
  [ "$(deletions)" -eq 0 ]
}

@test "the lock date is read with its offset" {
  # Two hours from now, written in UTC-05:00: its digits read as UTC would be three hours ago.
  local_digits="$(($(date +%s) + 7200 - 18000))"
  export FAKE_LOCK_DATE="$(utc "$local_digits" +%Y-%m-%dT%H:%M:%S-05:00)"

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 3 ]
  [ "$(deletions)" -eq 0 ]
}

@test "a recovery point that is not available is not tried" {
  export FAKE_STATUS=EXPIRED

  assert_vault sereno-prod-recovery "$point"

  [ "$status" -eq 1 ]
  [ "$(deletions)" -eq 0 ]
}

@test "the region comes from the recovery point's ARN" {
  assert_vault sereno-prod arn:aws:rds:us-east-1:111111111111:snapshot:awsbackup:job-0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0

  [ "$status" -eq 0 ]
  ! grep -v -- '--region us-east-1' "$CALLS"
}

@test "bad arguments" {
  assert_vault sereno-prod-recovery
  [ "$status" -eq 2 ]
  assert_vault "" "$point"
  [ "$status" -eq 2 ]
  assert_vault sereno-prod-recovery not-an-arn
  [ "$status" -eq 2 ]
  assert_vault 'sereno prod' "$point"
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

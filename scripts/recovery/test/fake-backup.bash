# A fake AWS CLI for AWS Backup (fake_backup): every call goes to $CALLS. The vault is locked as $FAKE_LOCKED says
# (empty: no Locked field), its LockDate is $FAKE_LOCK_DATE (ISO 8601 or epoch seconds; empty: none), and it lists
# $FAKE_POINTS (JSON). A recovery point's status is $FAKE_STATUS, and $FAKE_STATUS_AFTER once a deletion was asked.
# A deletion fails with $FAKE_DELETE as its error code and $FAKE_DELETE_MESSAGE as its message, or goes through
# when $FAKE_DELETE is "deleted".
# Defaults: a vault locked ten days ago whose deletions fail as Vault Lock's do.

fake_backup() {
  fakes="$BATS_TEST_TMPDIR/bin"
  export CALLS="$BATS_TEST_TMPDIR/calls" PATH="$fakes:$PATH"
  mkdir -p "$fakes"
  : >"$CALLS"
  export FAKE_LOCKED=true FAKE_LOCK_DATE FAKE_DELETE=InvalidRequestException FAKE_STATUS=COMPLETED FAKE_POINTS='[]'
  # The message AWS's knowledge center quotes for a locked vault.
  export FAKE_DELETE_MESSAGE="RecoveryPoint cannot be deleted or updated (Backup vault configured with Lock)"
  FAKE_LOCK_DATE="$(utc $(($(date +%s) - 864000)) +%Y-%m-%dT%H:%M:%S.123000+00:00)"
  cat >"$fakes/aws" <<'FAKE'
#!/usr/bin/env bash
printf 'aws %s\n' "$*" >>"$CALLS"
case "$1 $2" in
  "backup describe-backup-vault")
    jq -n --arg locked "$FAKE_LOCKED" --arg date "$FAKE_LOCK_DATE" '{BackupVaultName: "sereno-prod-recovery"}
      + (if $locked == "" then {} else {Locked: ($locked == "true")} end)
      + (if $date == "" then {} else {LockDate: (if ($date | test("^[0-9]+$")) then ($date | tonumber) else $date end)} end)' ;;
  "backup list-recovery-points-by-backup-vault")
    jq -n --argjson points "$FAKE_POINTS" '{RecoveryPoints: $points}' ;;
  "backup describe-recovery-point")
    [ -f "$CALLS.deleted" ] && { echo "An error occurred (ResourceNotFoundException) when calling the DescribeRecoveryPoint operation: not found" >&2; exit 254; }
    status="$FAKE_STATUS"
    [ -f "$CALLS.asked" ] && status="${FAKE_STATUS_AFTER:-$FAKE_STATUS}"
    jq -n --arg s "$status" '{Status: $s}' ;;
  "backup delete-recovery-point")
    : >"$CALLS.asked"
    case "$FAKE_DELETE" in
      deleted) : >"$CALLS.deleted" ;;
      *) echo "An error occurred ($FAKE_DELETE) when calling the DeleteRecoveryPoint operation: $FAKE_DELETE_MESSAGE" >&2; exit 254 ;;
    esac ;;
  *) exit 1 ;;
esac
FAKE
  chmod +x "$fakes/aws"
}

# utc <epoch seconds> <format>: that instant formatted in UTC, with GNU or BSD date.
utc() { date -u -d "@$1" "$2" 2>/dev/null || date -u -r "$1" "$2"; }

deletions() { grep -c 'delete-recovery-point' "$CALLS" || true; }

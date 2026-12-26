#!/usr/bin/env bash
# Proves that a backup vault locked in compliance mode keeps a recovery point: asks AWS Backup to delete it with
# credentials that may (the account's administrator) and passes only if AWS refuses (InvalidRequestException or
# AccessDeniedException) with a message that names the vault lock, and the point is still there. AWS's knowledge
# center quotes the message as "RecoveryPoint cannot be deleted or updated (Backup vault configured with Lock)"
# (https://repost.aws/knowledge-center/backup-vault-delete-troubleshoot), but the API reference documents none, so
# the pattern stays narrow; pin it to the exact string after the first live run, whose full answer this script
# prints. It never asks while the vault is not locked in compliance mode, where the point would really go, nor
# during the lock's grace days, while the lock can still be removed.
# The region is the recovery point's, read from its ARN.
# https://docs.aws.amazon.com/aws-backup/latest/devguide/vault-lock.html
# Exits 0 when the deletion is refused; 1 when it is not, or on any other error; 2 on bad arguments; 3 during the
# grace days; 4 when the vault is not locked in compliance mode.
# Usage: assert-vault-immutable.sh <vault> <recovery-point-arn>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <vault> <recovery-point-arn>" >&2; exit 2; }

[ $# -eq 2 ] || usage
vault="$1" point="$2"
[[ "$vault" =~ ^[A-Za-z0-9_.-]{2,50}$ ]] || usage
[[ "$point" =~ ^arn:aws:(backup|rds|dynamodb):([a-z0-9-]+):[0-9]{12}:.+$ ]] || usage
region="${BASH_REMATCH[2]}"

error="$(mktemp)"
trap 'rm -f "$error"' EXIT

# Compliance mode is the lock with a LockDate, the end of its grace days. The CLI prints it as ISO 8601 with an
# offset (or as epoch seconds with cli_timestamp_format = none).
# shellcheck disable=SC2016 # jq variables, not shell ones
lock="$(aws backup describe-backup-vault --backup-vault-name "$vault" --region "$region" --output json | jq -r '
  def epoch: if type == "number" then floor
    else capture("^(?<t>[0-9-]+T[0-9:]+)(\\.[0-9]+)?(?<z>Z|[+-][0-9]{2}:[0-9]{2})$") as $m
      | ($m.t + "Z" | fromdateiso8601)
        - (if $m.z == "Z" then 0 else ($m.z[0:1] + "1" | tonumber) * (($m.z[1:3] | tonumber) * 3600 + ($m.z[4:6] | tonumber) * 60) end)
    end;
  if .Locked == true and .LockDate != null then .LockDate | epoch else "none" end')"
if [ "$lock" = none ]; then
  echo "$vault is not locked in compliance mode: nothing was asked." >&2
  exit 4
fi
if [ "$lock" -gt "$(date +%s)" ]; then
  echo "$vault's lock can still be changed until $(date -u -d "@$lock" +%FT%TZ 2>/dev/null || date -u -r "$lock" +%FT%TZ): nothing was asked."
  exit 3
fi

point_status() { aws backup describe-recovery-point --backup-vault-name "$vault" --recovery-point-arn "$point" --region "$region" --output json | jq -r .Status; }

before="$(point_status)"
case "$before" in
  COMPLETED | AVAILABLE) ;;
  *) echo "$point is $before, not a recovery point to try." >&2; exit 1 ;;
esac

if aws backup delete-recovery-point --backup-vault-name "$vault" --recovery-point-arn "$point" --region "$region" 2>"$error"; then
  echo "$point was deleted from $vault: the vault lock did not protect it." >&2
  exit 1
fi
echo "AWS answered: $(cat "$error")"
if ! grep -Eiq '\((InvalidRequestException|AccessDeniedException)\).*(vault configured with lock|vault lock|locked (backup )?vault|vault is locked)' "$error"; then
  echo "That refusal does not name the vault lock, so it does not prove the lock holds." >&2
  exit 1
fi

after="$(point_status)" || { echo "$point is gone from $vault after the refusal." >&2; exit 1; }
case "$after" in
  DELETING | EXPIRED) echo "$point is $after after the refusal." >&2; exit 1 ;;
esac
echo "$vault refused to delete $point."

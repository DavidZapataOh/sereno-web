#!/usr/bin/env bash
# Runs a shell command as root on an EC2 instance through Systems Manager Run Command
# (AWS-RunShellScript), waits for it and prints its output.
# Exits 0 when the command succeeds, 1 when it fails or times out, 2 on bad arguments and 3 when
# the instance cannot run anything: it does not exist, is not running, or its agent stays offline
# for <timeout-seconds>, which also bounds the command. SSM_POLL_SECONDS sets the polling interval.
# Usage: ssm-run.sh <instance-id> <timeout-seconds> <command>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <instance-id> <timeout-seconds> <command>" >&2; exit 2; }

[ $# -eq 3 ] || usage
instance="$1" timeout="$2" command="$3"
[[ "$instance" =~ ^i-[0-9a-f]{8,17}$ ]] || usage
[[ "$timeout" =~ ^[0-9]+$ ]] || usage
poll="${SSM_POLL_SECONDS:-5}"

unreachable() { echo "$instance cannot run commands: $1" >&2; exit 3; }

state="$(aws ec2 describe-instances --instance-ids "$instance" \
  --query 'Reservations[0].Instances[0].State.Name' --output text 2>&1)" \
  || { grep -q InvalidInstanceID.NotFound <<<"$state" && unreachable "it does not exist"; echo "$state" >&2; exit 1; }
[ "$state" = running ] || unreachable "it is $state"

deadline=$((SECONDS + timeout))
while :; do
  # A failing call is an error to surface, not an agent that is offline.
  ping="$(aws ssm describe-instance-information --filters "Key=InstanceIds,Values=$instance" \
    --query 'InstanceInformationList[0].PingStatus' --output text)" || exit 1
  [ "$ping" != Online ] || break
  [ "$SECONDS" -lt "$deadline" ] || unreachable "its SSM agent is not online"
  sleep "$poll"
done

params="$(mktemp)"
trap 'rm -f "$params"' EXIT
jq -n --arg command "$command" --arg timeout "$timeout" \
  '{commands: [$command], executionTimeout: [$timeout]}' >"$params"
id="$(aws ssm send-command --instance-ids "$instance" --document-name AWS-RunShellScript \
  --comment "sereno $(basename "$0")" --parameters "file://$params" --query Command.CommandId --output text)"

# The agent's own timeout ends the command; this bound only covers a lost invocation.
deadline=$((SECONDS + timeout + 120))
while :; do
  sleep "$poll"
  # Right after send-command the invocation may not exist yet.
  if result="$(aws ssm get-command-invocation --command-id "$id" --instance-id "$instance" --output json 2>/dev/null)"; then
    status="$(jq -r .Status <<<"$result")"
    case "$status" in
      Pending | InProgress | Delayed | Cancelling) ;;
      *)
        jq -j .StandardOutputContent <<<"$result"
        jq -j .StandardErrorContent <<<"$result" >&2
        [ "$status" = Success ] && exit 0
        echo "command $id on $instance ended $status" >&2
        exit 1
        ;;
    esac
  fi
  [ "$SECONDS" -lt "$deadline" ] || { echo "command $id on $instance did not finish" >&2; exit 1; }
done

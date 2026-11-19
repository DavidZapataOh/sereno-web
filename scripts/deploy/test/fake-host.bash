# A fake `aws`, first on PATH, that plays one environment's host for the deploy scripts. SSM Parameter Store
# holds its instance id and each service's deployed commit ($FAKE_DEPLOYED for the API, $FAKE_DEPLOYED_WORKER
# for the worker: a commit, none, or missing); EC2 says
# it runs and its agent is online; Run Command hands each command to the test's $FAKE_RUN, which prints the
# GetCommandInvocation response the command gets (fake-invocation builds one). Every call is logged to
# $CALLS and every command sent to $COMMANDS, one per line.

fake_host() {
  fakes="$BATS_TEST_TMPDIR/bin"
  export CALLS="$BATS_TEST_TMPDIR/calls" COMMANDS="$BATS_TEST_TMPDIR/commands" FAKE_STATE="$BATS_TEST_TMPDIR/ssm"
  export FAKE_ENV="${1:-prod}" FAKE_RUN="$BATS_TEST_TMPDIR/run" SSM_POLL_SECONDS=0
  mkdir -p "$fakes" "$FAKE_STATE"
  : >"$CALLS" && : >"$COMMANDS"

  cat >"$fakes/aws" <<'FAKE'
#!/usr/bin/env bash
printf 'aws %s\n' "$*" >>"$CALLS"
arg() { local name="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$name" ] && { echo "$2"; return; }; shift; done; }
case "$1 $2" in
  "ssm get-parameter")
    case "$(arg --name "$@")" in
      "/sereno/$FAKE_ENV/deployed/api") deployed="${FAKE_DEPLOYED:-none}" ;;
      "/sereno/$FAKE_ENV/deployed/worker") deployed="${FAKE_DEPLOYED_WORKER:-none}" ;;
      *) deployed= ;;
    esac
    if [ -n "$deployed" ]; then
      if [ "$deployed" = missing ]; then
        echo "An error occurred (ParameterNotFound) when calling the GetParameter operation: " >&2
        exit 254
      fi
      echo "$deployed"
      exit 0
    fi
    [ "$(arg --name "$@")" = "/sereno/$FAKE_ENV/host/instance_id" ] || exit 1
    if [ -n "${FAKE_NO_HOST:-}" ]; then
      echo "An error occurred (ParameterNotFound) when calling the GetParameter operation: " >&2
      exit 254
    fi
    [ -z "${FAKE_STDERR:-}" ] || echo "$FAKE_STDERR" >&2
    echo "${FAKE_INSTANCE_ID:-i-0123456789abcdef0}" ;;
  "ssm put-parameter") ;;
  "ec2 describe-instances") echo "${FAKE_INSTANCE_STATE:-running}" ;;
  "ssm describe-instance-information") echo Online ;;
  "ssm send-command")
    params="$(arg --parameters "$@")"
    command="$(jq -r '.commands[0]' "${params#file://}")"
    printf '%s\n' "$command" >>"$COMMANDS"
    id="command-$(wc -l <"$COMMANDS" | tr -d ' ')"
    "$FAKE_RUN" "$command" "$(jq -r '.executionTimeout[0]' "${params#file://}")" >"$FAKE_STATE/$id"
    echo "$id" ;;
  "ssm get-command-invocation") cat "$FAKE_STATE/$(arg --command-id "$@")" ;;
  *) echo "fake aws: unexpected call: $*" >&2; exit 1 ;;
esac
FAKE

  # fake-invocation <exit code> [stdout file] [stderr]: Run Command's answer for a command that ended so.
  cat >"$fakes/fake-invocation" <<'FAKE'
#!/usr/bin/env bash
code="$1" out="${2:-/dev/null}" err="${3:-}"
jq -n --argjson code "$code" --rawfile out "$out" --arg err "$err" '{
  CommandId: "11111111-2222-3333-4444-555555555555", InstanceId: "i-0123456789abcdef0",
  DocumentName: "AWS-RunShellScript", PluginName: "aws:runShellScript", ResponseCode: $code,
  Status: (if $code == 0 then "Success" else "Failed" end), StatusDetails: (if $code == 0 then "Success" else "Failed" end),
  StandardOutputContent: $out, StandardErrorContent: $err
}'
FAKE
  chmod +x "$fakes/aws" "$fakes/fake-invocation"
  PATH="$fakes:$PATH"
}

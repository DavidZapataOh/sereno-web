#!/usr/bin/env bash
# Runs ssm-run.sh against a fake `aws` that plays EC2 and Systems Manager Run Command.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../ssm-run.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
# Counts the calls of one operation, so a status can change between polls.
calls() { grep -c -- "$1" "$FAKE_AWS_LOG"; }
case "$1 $2" in
  "ec2 describe-instances")
    if [ "$FAKE_INSTANCE" = missing ]; then
      echo "An error occurred (InvalidInstanceID.NotFound) when calling the DescribeInstances operation: The instance ID 'i-0123456789abcdef0' does not exist" >&2
      exit 254
    fi
    echo "$FAKE_INSTANCE"
    ;;
  "ssm describe-instance-information")
    if [ -n "${FAKE_SSM_DENY:-}" ]; then
      echo "An error occurred (AccessDeniedException) when calling the DescribeInstanceInformation operation" >&2
      exit 254
    fi
    # Online from the FAKE_ONLINE_AFTER-th call on.
    if [ "$(calls describe-instance-information)" -ge "${FAKE_ONLINE_AFTER:-1}" ]; then echo Online; else echo None; fi
    ;;
  "ssm send-command")
    args="$*"
    params="${args##*--parameters file://}"
    cp "${params%% *}" "$FAKE_PARAMS"
    echo 11111111-2222-3333-4444-555555555555
    ;;
  "ssm get-command-invocation")
    if [ "$(calls get-command-invocation)" -eq 1 ]; then
      echo "An error occurred (InvocationDoesNotExist) when calling the GetCommandInvocation operation:" >&2
      exit 254
    fi
    if [ "$(calls get-command-invocation)" -eq 2 ]; then status=InProgress; else status="$FAKE_RESULT"; fi
    jq -n --arg status "$status" '{Status: $status, StandardOutputContent: "deployed\n", StandardErrorContent: ""}'
    ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log"
export FAKE_PARAMS="$work/params.json"
export SSM_POLL_SECONDS=0
instance=i-0123456789abcdef0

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

# check <description> <command...>: passes when the command succeeds.
check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

run() {
  : >"$FAKE_AWS_LOG"
  rm -f "$FAKE_PARAMS"
  out="$(bash "$script" "$@" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

export FAKE_INSTANCE=running FAKE_RESULT=Success FAKE_ONLINE_AFTER=3
# shellcheck disable=SC2016 # expanded on the host, not here
run "$instance" 600 'sereno-deploy api v2 "$sha"'
expect 0 deployed "waits for the agent, runs the command and prints its output"
if jq -e '.commands == ["sereno-deploy api v2 \"$sha\""] and .executionTimeout == ["600"]' "$FAKE_PARAMS" >/dev/null; then
  report ok
else
  report no "the command reaches the host verbatim, with its timeout: $(cat "$FAKE_PARAMS" 2>/dev/null)"
fi
check "runs through AWS-RunShellScript" grep -q -- "--document-name AWS-RunShellScript" "$FAKE_AWS_LOG"

export FAKE_RESULT=Failed FAKE_ONLINE_AFTER=1
run "$instance" 600 false
expect 1 deployed "a failed command exits 1 with its output"

export FAKE_RESULT=TimedOut
run "$instance" 600 'sleep 900'
expect 1 deployed "a command that times out exits 1"

export FAKE_INSTANCE=stopped
run "$instance" 600 true
expect 3 "" "a stopped host cannot run anything"
check "nothing is sent to a stopped host" test "$(grep -c send-command "$FAKE_AWS_LOG")" -eq 0

export FAKE_INSTANCE=missing
run "$instance" 600 true
expect 3 "" "a host that no longer exists"

export FAKE_INSTANCE=running FAKE_ONLINE_AFTER=1000
run "$instance" 2 true
expect 3 "" "an agent that never comes online"

export FAKE_ONLINE_AFTER=1 FAKE_SSM_DENY=1
run "$instance" 600 true
expect 1 "" "an API error is reported, not taken for an offline agent"
unset FAKE_SSM_DENY

run "$instance" 600
expect 2 "" "without a command"
run i-bad 600 true
expect 2 "" "an instance id that is not one"
run "$instance" soon true
expect 2 "" "a timeout that is not a number"

echo "$passed passed"
[ "$failed" -eq 0 ]

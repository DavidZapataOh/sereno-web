#!/usr/bin/env bash
# Runs in-account.sh against a fake `aws` that returns canary credentials.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../in-account.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
case "$1 $2" in
  "organizations list-accounts")
    printf '{"Accounts":[%s]}' "$FAKE_ACCOUNTS"
    ;;
  "sts assume-role")
    printf '%s' '{"Credentials":{"AccessKeyId":"ASIASECRETCANARY","SecretAccessKey":"key-SECRETCANARY","SessionToken":"token-SECRETCANARY","Expiration":"2026-11-17T01:00:00Z"}}'
    ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log"
export FAKE_ACCOUNTS='{"Id":"222222222222","Name":"sereno-prod"},{"Id":"333333333333","Name":"sereno-staging"}'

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
  : >"$FAKE_AWS_LOG"
  out="$("$@" 2>"$work/stderr")"
  status=$?
  err="$(cat "$work/stderr")"
}

expect_status() {
  if [ "$status" -eq "$1" ]; then report ok; else report no "$2: expected exit $1, got $status ($err)"; fi
}

run env -u AWS_PROFILE bash "$script" staging -- true
expect_status 2 "without AWS_PROFILE"

run env AWS_PROFILE=other bash "$script" staging -- true
expect_status 2 "with another AWS_PROFILE"

run env AWS_PROFILE=sereno bash "$script" qa -- true
expect_status 2 "unknown environment"

run env AWS_PROFILE=sereno FAKE_ACCOUNTS='{"Id":"222222222222","Name":"sereno-prod"}' bash "$script" staging -- true
expect_status 2 "account missing from the organization"

run env AWS_PROFILE=sereno bash "$script" staging
expect_status 2 "missing command"

run env AWS_PROFILE=sereno bash "$script" staging -- printenv AWS_SESSION_TOKEN
expect_status 0 "printenv"
if [ "$out" = token-SECRETCANARY ]; then report ok; else report no "child should see the session token, got: $out"; fi

run env AWS_PROFILE=sereno bash "$script" staging -- true
expect_status 0 "true"
case "$out$err" in
  *SECRETCANARY*) report no "credentials leaked to stdout or stderr" ;;
  *) report ok ;;
esac
if grep -q SECRETCANARY "$FAKE_AWS_LOG"; then report no "credentials reached aws argv"; else report ok; fi
if grep -q -- "--role-arn arn:aws:iam::333333333333:role/OrganizationAccountAccessRole --role-session-name sereno-claude-[0-9]* --duration-seconds 3600" "$FAKE_AWS_LOG"; then
  report ok
else
  report no "unexpected assume-role call: $(cat "$FAKE_AWS_LOG")"
fi

# shellcheck disable=SC2016 # expanded by the child shell
run env AWS_PROFILE=sereno bash "$script" staging -- bash -c 'printf %s "${AWS_PROFILE-unset}:$AWS_ACCESS_KEY_ID"'
if [ "$out" = unset:ASIASECRETCANARY ]; then report ok; else report no "child should run without AWS_PROFILE, got: $out"; fi

run env AWS_PROFILE=sereno bash "$script" prod -- bash -c 'exit 7'
expect_status 7 "child exit status"

if [ -f "$script" ] && ! grep -q 'env AWS_' "$script"; then report ok; else report no "script passes credentials through env argv"; fi

echo "$passed passed"
[ "$failed" -eq 0 ]

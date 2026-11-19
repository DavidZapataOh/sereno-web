#!/usr/bin/env bash
# Runs db-bootstrap.sh against fakes of `aws` (SSM, Secrets Manager, Session Manager) and `psql`.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../db-bootstrap.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A password with the characters a password file escapes.
password='p:a\ss'
endpoint=sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com

mkdir "$work/bin"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
case "$1 $2" in
  "configure get") echo "${FAKE_CLI_HISTORY:-}" ;;
  "ssm get-parameter")
    [ -z "${FAKE_PARAM_FAILS:-}" ] || { echo "An error occurred (ParameterNotFound)" >&2; exit 254; }
    case "$4" in
      /sereno/staging/host/instance_id) echo i-0123456789abcdef0 ;;
      /sereno/staging/database/endpoint) echo sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com ;;
      /sereno/staging/database/port) echo 5432 ;;
      /sereno/staging/database/master_secret_arn) echo arn:aws:secretsmanager:us-east-1:111111111111:secret:rds-master ;;
      *) exit 254 ;;
    esac
    ;;
  "secretsmanager get-secret-value") jq -cn --arg password "$FAKE_PASSWORD" '{username: "sereno", password: $password}' ;;
  "ssm describe-instance-information") echo Online ;;
  "ssm start-session")
    args="$*"
    params="${args##*--parameters }"
    printf '%s\n' "$params" >"$FAKE_SESSION_PARAMS"
    [ -z "${FAKE_SESSION_FAILS:-}" ] || { echo "An error occurred (TargetNotConnected)"; exit 254; }
    printf '\nStarting session with SessionId: s-0123456789abcdef0\nPort 15432 opened for sessionId s-0123456789abcdef0.\nWaiting for connections...\n'
    exec sleep 59.123
    ;;
  "ssm terminate-session") ;;
  *) exit 1 ;;
esac
FAKE
cat >"$work/bin/psql" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$@" >"$FAKE_PSQL_ARGS"
printf '%s\n' "$PGPASSFILE" >"$FAKE_PSQL_PASSFILE"
cp "$PGPASSFILE" "$FAKE_PSQL_PASSFILE.content"
stat -c %a "$PGPASSFILE" 2>/dev/null >"$FAKE_PSQL_PASSFILE.mode" || stat -f %Lp "$PGPASSFILE" >"$FAKE_PSQL_PASSFILE.mode"
exit "${FAKE_PSQL_STATUS:-0}"
FAKE
printf '#!/usr/bin/env bash\n' >"$work/bin/session-manager-plugin"
chmod +x "$work/bin/"*

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log" FAKE_SESSION_PARAMS="$work/session.json" FAKE_PSQL_ARGS="$work/psql.args"
export FAKE_PSQL_PASSFILE="$work/passfile" FAKE_PASSWORD="$password"
export DB_BOOTSTRAP_POLL_SECONDS=0 DB_BOOTSTRAP_WAIT_SECONDS=5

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

check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

run() {
  : >"$FAKE_AWS_LOG"
  rm -f "$FAKE_PSQL_ARGS" "$FAKE_PSQL_PASSFILE"* "$FAKE_SESSION_PARAMS"
  bash "$script" "$@" >"$work/stdout" 2>"$work/stderr"
  status=$?
}

expect_status() {
  if [ "$status" -eq "$1" ]; then report ok; else report no "$2: expected exit $1, got $status ($(cat "$work/stderr"))"; fi
}

psql_has() { grep -qxF -- "$1" "$FAKE_PSQL_ARGS"; }
no_session_left() { ! pgrep -f "sleep 59.123" >/dev/null; }

run staging
expect_status 0 "bootstraps staging"
one_transaction() { psql_has --single-transaction && psql_has ON_ERROR_STOP=1 && grep -qE '/infra/scripts/db-bootstrap\.sql$' "$FAKE_PSQL_ARGS"; }
check "runs the bootstrap file in one transaction, stopping at the first error" one_transaction
check "verifies the database's certificate and name through the forwarded port" \
  psql_has "host='$endpoint' hostaddr=127.0.0.1 port='15432' dbname='sereno' user='sereno' sslmode=verify-full sslrootcert='$(cd .. && pwd)/../../crates/store/rds-ca.pem'"
check "the CA bundle psql is given exists" test -s "$PWD/../../../crates/store/rds-ca.pem"
forwards() { jq -e --arg host "$endpoint" '. == {host: [$host], portNumber: ["5432"], localPortNumber: ["15432"]}' "$FAKE_SESSION_PARAMS" >/dev/null; }
check "forwards to the database's endpoint and port" forwards
check "the session runs on the stack's host" grep -q -- "start-session --target i-0123456789abcdef0 --document-name AWS-StartPortForwardingSessionToRemoteHost" "$FAKE_AWS_LOG"
check "the password file escapes ':' and '\\'" test "$(cat "$FAKE_PSQL_PASSFILE.content")" = '*:*:*:sereno:p\:a\\ss'
check "only its owner reads the password file" test "$(cat "$FAKE_PSQL_PASSFILE.mode")" = 600
check "the password file is removed" test ! -e "$(cat "$FAKE_PSQL_PASSFILE")"
password_hidden() { ! grep -qF -- "$password" "$FAKE_AWS_LOG" "$FAKE_PSQL_ARGS"; }
check "the password is in no command line" password_hidden
check "the session is ended" grep -q -- "ssm terminate-session --session-id s-0123456789abcdef0" "$FAKE_AWS_LOG"
check "no session process is left behind" no_session_left

FAKE_PSQL_STATUS=3 run staging
expect_status 1 "a failing bootstrap fails the script"
check "and still ends the session" grep -q -- "terminate-session" "$FAKE_AWS_LOG"
check "and removes the password file" test ! -e "$(cat "$FAKE_PSQL_PASSFILE")"
check "and leaves no session process" no_session_left

FAKE_SESSION_FAILS=1 run staging
expect_status 1 "a session that does not open"
check "says why" grep -q "TargetNotConnected" "$work/stderr"
check "and runs nothing" test ! -e "$FAKE_PSQL_ARGS"

FAKE_CLI_HISTORY=enabled run staging
expect_status 1 "the AWS CLI's command history would record the password"
check "says so" grep -q "command history is enabled" "$work/stderr"
no_secret_read() { ! grep -q secretsmanager "$FAKE_AWS_LOG"; }
check "and reads no secret" no_secret_read

FAKE_PARAM_FAILS=1 run staging
expect_status 1 "a missing parameter"
check "names it" grep -q "cannot read /sereno/staging/host/instance_id from SSM" "$work/stderr"

run
expect_status 2 "without a stack"
run dev
expect_status 2 "a stack that does not exist"

# Only the fakes and the base system, where no Session Manager plugin lives.
mkdir "$work/without-plugin"
ln -s "$work/bin/aws" "$work/bin/psql" "$(command -v jq)" "$work/without-plugin/"
PATH="$work/without-plugin:/usr/bin:/bin" run staging
expect_status 1 "without the Session Manager plugin"
check "names what is missing" grep -q "session-manager-plugin is not installed" "$work/stderr"

echo "$passed passed"
[ "$failed" -eq 0 ]

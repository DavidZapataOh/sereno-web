#!/usr/bin/env bash
# Runs db-bootstrap.sql on a stack's database as the RDS master user: the extensions and the IAM login users that
# migrations, run as the unprivileged migrator, cannot create. Run it in staging's `up` before the first deploy, and
# once when prod is enabled; running it again changes nothing.
# psql runs here, on the caller's machine, and reaches the database through an SSM port-forwarding session on the
# stack's host. The master password goes from Secrets Manager into a private password file here, and from psql over
# TLS (verify-full against the RDS CAs) to the database: never onto the host, into argv or into shell history.
# Needs the AWS CLI with the Session Manager plugin, psql and jq.
# Exits 0 when the script ran, 1 when anything failed and 2 on bad arguments. DB_BOOTSTRAP_PORT sets the local port
# (default 15432), DB_BOOTSTRAP_WAIT_SECONDS how long to wait for the host's agent and the session (default 300).
# Usage: db-bootstrap.sh <stack>
set -euo pipefail

usage() { echo "usage: $(basename "$0") staging|prod" >&2; exit 2; }

[ $# -eq 1 ] || usage
stack="$1"
[[ "$stack" =~ ^(staging|prod)$ ]] || usage
here="$(cd "$(dirname "$0")" && pwd)"
sql="$here/db-bootstrap.sql"
ca="$here/../../crates/store/rds-ca.pem"
# The application database (modules/database), also pg_cron's cron.database_name.
database=sereno
local_port="${DB_BOOTSTRAP_PORT:-15432}"
wait="${DB_BOOTSTRAP_WAIT_SECONDS:-300}"
poll="${DB_BOOTSTRAP_POLL_SECONDS:-2}"

for tool in aws session-manager-plugin psql jq; do
  command -v "$tool" >/dev/null || { echo "db-bootstrap: $tool is not installed" >&2; exit 1; }
done

# The AWS CLI's command history, when enabled, records responses, the master password included.
# https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-files.html#cli-config-cli_history
if [ "$(aws configure get cli_history 2>/dev/null)" = enabled ]; then
  echo "db-bootstrap: the AWS CLI's command history is enabled and would record the master password; disable cli_history first" >&2
  exit 1
fi

param() {
  aws ssm get-parameter --name "/sereno/$stack/$1" --query Parameter.Value --output text ||
    { echo "db-bootstrap: cannot read /sereno/$stack/$1 from SSM" >&2; exit 1; }
}
host="$(param host/instance_id)"
endpoint="$(param database/endpoint)"
port="$(param database/port)"
secret="$(param database/master_secret_arn)"

work="$(mktemp -d)"
session_pid=""
cleanup() {
  if [ -n "$session_pid" ]; then
    session_id="$(sed -n 's/^Starting session with SessionId: //p' "$work/session.log" | tr -d '\r')"
    [ -z "$session_id" ] || aws ssm terminate-session --session-id "$session_id" >/dev/null 2>&1 || true
    pkill -P "$session_pid" 2>/dev/null || true
    kill "$session_pid" 2>/dev/null || true
    wait "$session_pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

# libpq's password file, readable only by this user: *:*:*:<user>:<password>, with ':' and '\' escaped.
# https://www.postgresql.org/docs/18/libpq-pgpass.html
(
  umask 077
  aws secretsmanager get-secret-value --secret-id "$secret" --query SecretString --output text |
    jq -r '"*:*:*:" + ([.username, .password] | map(gsub("\\\\"; "\\\\") | gsub(":"; "\\:")) | join(":"))' \
      >"$work/pgpass"
) || { echo "db-bootstrap: cannot read the master secret" >&2; exit 1; }
# RDS master user names are letters and digits only, so the field needs no unescaping.
user="$(cut -d: -f4 "$work/pgpass")"

deadline=$((SECONDS + wait))
until [ "$(aws ssm describe-instance-information --filters "Key=InstanceIds,Values=$host" \
  --query 'InstanceInformationList[0].PingStatus' --output text)" = Online ]; do
  [ "$SECONDS" -lt "$deadline" ] || { echo "db-bootstrap: the SSM agent of $host is not online" >&2; exit 1; }
  sleep "$poll"
done

# https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-sessions-start.html#sessions-remote-port-forwarding
: >"$work/session.log"
aws ssm start-session --target "$host" --document-name AWS-StartPortForwardingSessionToRemoteHost \
  --parameters "$(jq -cn --arg host "$endpoint" --arg port "$port" --arg local "$local_port" \
    '{host: [$host], portNumber: [$port], localPortNumber: [$local]}')" >"$work/session.log" 2>&1 &
session_pid=$!
until grep -q "Waiting for connections" "$work/session.log"; do
  if ! kill -0 "$session_pid" 2>/dev/null || [ "$SECONDS" -ge "$deadline" ]; then
    echo "db-bootstrap: the port-forwarding session did not open:" >&2
    cat "$work/session.log" >&2
    exit 1
  fi
  sleep "$poll"
done

# A conninfo value in single quotes, with \ and ' escaped.
# https://www.postgresql.org/docs/18/libpq-connect.html#LIBPQ-CONNSTRING-KEYWORD-VALUE
quote() { local value="${1//\\/\\\\}"; printf "'%s'" "${value//\'/\\\'}"; }
conninfo="host=$(quote "$endpoint") hostaddr=127.0.0.1 port=$(quote "$local_port") dbname=$(quote "$database")"
conninfo+=" user=$(quote "$user") sslmode=verify-full sslrootcert=$(quote "$ca")"
# hostaddr connects to the forwarded port while verify-full checks the certificate against the RDS endpoint's name.
PGPASSFILE="$work/pgpass" PGCONNECT_TIMEOUT=30 psql -X -q -v ON_ERROR_STOP=1 --single-transaction -f "$sql" "$conninfo" ||
  { echo "db-bootstrap: psql failed on $stack's database" >&2; exit 1; }
echo "db-bootstrap: $stack's database has its extensions and users."

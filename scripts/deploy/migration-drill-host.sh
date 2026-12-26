#!/usr/bin/env bash
# The host's side of the migration drill (migration-drill.sh), run as root through Run Command from the
# private directory the drill unpacks it into, beside the drill's SQL (tests/migration-drill) and the RDS CA
# bundle. Staging only.
#   prepare        installs psql and pgbench (the AL2023 PostgreSQL 18 client; the host is replaced at the
#                  session's end) and seeds drill.drill_load (seed.sql).
#   pgbench <s>    writes to drill.drill_load for <s> seconds with 8 clients (drill_write.sql), prints pgbench's
#                  output and, last, "pgbench exited <status>". It writes 200 transactions a second, one for each
#                  request the drill sends: without a pace it takes all of a db.t4g.micro (about 990 a second, CPU
#                  over 95 %, memory swapping) and every answer stalls, with or without migrations.
#   migrate        applies the drill's migrations in order, with the session limits the application's runner
#                  sets (lock_timeout 3 s, statement_timeout 10 min). psql sends one statement at a time in
#                  autocommit, so concurrent index builds and batched DO blocks run as they do there.
#   cleanup        stops pgbench and drops the drill's schema.
# Connects as migrator with an IAM token, from the API's database settings in /etc/sereno/env, over TLS that
# verifies the RDS endpoint against the CA bundle. The token goes into a libpq password file only root can
# read, never into argv, in a private directory that goes with it when the step ends, however it ends. The
# drill's objects live in the drill schema only; none of this goes through the application's migrations or
# their history.
# Exits as the step's command does, 1 when a migration fails and 2 on bad arguments or outside staging.
# Usage: migration-drill-host.sh prepare | pgbench <seconds> | migrate | cleanup
set -euo pipefail

usage() { echo "usage: $(basename "$0") prepare | pgbench <seconds> | migrate | cleanup" >&2; exit 2; }

case "$#:${1:-}" in
  1:prepare | 1:migrate | 1:cleanup) ;;
  2:pgbench) [[ "$2" =~ ^[0-9]+$ ]] || usage ;;
  *) usage ;;
esac
step="$1"
here="$(cd "$(dirname "$0")" && pwd)"
etc="${SERENO_ETC:-/etc/sereno}"

# setting <file> <key>: a value from a systemd environment file, read rather than sourced.
setting() { sed -n "s/^$2=//p" "$etc/$1" | tail -1; }
[ "$(setting deploy.env SERENO_ENV)" = staging ] || { echo "the migration drill runs in staging only" >&2; exit 2; }

export PGHOST PGPORT PGDATABASE
PGHOST="$(setting env DATABASE_HOST)" PGPORT="$(setting env DATABASE_PORT)" PGDATABASE="$(setting env DATABASE_NAME)"
secrets="$(mktemp -d)"
trap 'rm -rf "$secrets"' EXIT
export PGUSER=migrator PGSSLMODE=verify-full PGSSLROOTCERT="$here/rds-ca.pem" PGPASSFILE="$secrets/pgpass" PGAPPNAME=migration-drill
limits='-c lock_timeout=3s -c statement_timeout=10min'

# A fresh token (valid 15 minutes for new connections) in libpq's password file, with ':' and '\' escaped.
# The CLI signs it for the host's own region, which it reads from the instance metadata like the host's other
# scripts; the services' environment file has no region.
# https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/UsingWithRDS.IAMDBAuth.Connecting.AWSCLI.PostgreSQL.html
# https://www.postgresql.org/docs/18/libpq-pgpass.html
token() {
  local token
  token="$(aws rds generate-db-auth-token --hostname "$PGHOST" --port "$PGPORT" --username "$PGUSER")"
  (umask 077 && printf '*:*:*:%s:%s\n' "$PGUSER" "$(sed 's/\\/\\\\/g; s/:/\\:/g' <<<"$token")" >"$PGPASSFILE")
}

sql() { psql -X -q -v ON_ERROR_STOP=1 "$@"; }

case "$step" in
  prepare)
    dnf install -y -q postgresql18 postgresql18-contrib
    psql --version && pgbench --version
    token
    PGOPTIONS="$limits" sql -f "$here/seed.sql"
    ;;
  pgbench)
    token
    code=0
    pgbench -n -c 8 -R 200 -L 1000 -T "$2" -f "$here/drill_write.sql" 2>&1 || code=$?
    echo "pgbench exited $code"
    exit "$code"
    ;;
  migrate)
    token
    for file in "$here"/[0-9][0-9][0-9][0-9]_*.up.sql; do
      start="$(date +%s.%N)"
      PGOPTIONS="$limits" sql -f "$file" || { echo "$(basename "$file") failed" >&2; exit 1; }
      echo "applied $(basename "$file") in $(awk -v s="$start" -v e="$(date +%s.%N)" 'BEGIN { printf "%.3f", e - s }') s"
    done
    ;;
  cleanup)
    pkill -x pgbench || true
    token
    PGOPTIONS="$limits" sql -c 'DROP SCHEMA IF EXISTS drill CASCADE'
    ;;
esac

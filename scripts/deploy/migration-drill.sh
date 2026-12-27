#!/usr/bin/env bash
# The zero-downtime migration drill, in staging: the drill's migrations (tests/migration-drill) change a busy
# table of a million rows while users and the application keep working, and the drill passes only if nobody
# notices (jq/migration-drill.jq).
#   migration-drill.sh run <out-dir>
#     1. Unpacks the drill's SQL, the host's side (migration-drill-host.sh) and the RDS CA bundle into a private
#        directory on the staging host, installs psql and pgbench there and seeds drill.drill_load.
#     2. For 10 minutes: pgbench writes 200 transactions a second to drill.drill_load from the host, and oha sends 200
#        requests a second from here to the API's /readyz (which reads the database), the first minute apart
#        as the baseline. oha keeps every answer of the rest in <out-dir>/load.db (needs sqlite3).
#     3. 15 seconds after the first minute, applies the migrations on the host.
#     4. Judges it: no 5xx, every request answered, p99 under load and while the migrations ran below twice the
#        first minute's, no answer while they ran taking a second or more, pgbench without errors, on pace and
#        with no write held up for a second, and the migrations done before the load ends. Writes <out-dir>/report.json, prints it
#        on one line and exits 0 only when the drill passes.
#     The drill's schema and the host's directory are removed at the end, whatever happened.
#   migration-drill.sh credits <out-dir>
#     Adds to <out-dir>/report.json how low the database's CPU credits went during the drill (CloudWatch,
#     needs cloudwatch:GetMetricStatistics). Running out of them is data for moving to a larger class, not a
#     failed drill; when they cannot be read the report says null.
# Exits 1 when the drill fails or the host cannot be prepared, and 2 on bad arguments.
# Usage: migration-drill.sh run|credits <out-dir>
set -euo pipefail

usage() { echo "usage: $(basename "$0") run|credits <out-dir>" >&2; exit 2; }

[ $# -eq 2 ] && [[ "$1" =~ ^(run|credits)$ ]] || usage
mode="$1" out="$2"
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
report="$out/report.json"

if [ "$mode" = credits ]; then
  [ -s "$report" ] || { echo "no drill report in $out" >&2; exit 1; }
  # The instance modules/database names; credit metrics come every 5 minutes, so the window has a margin.
  instance=sereno-staging
  from="$(jq -r '.times.started - 300 | todate' "$report")"
  to="$(jq -r '[.times.load_finished, .times.pgbench_finished] | max + 300 | todate' "$report")"
  metric() {
    aws cloudwatch get-metric-statistics --namespace AWS/RDS --metric-name "$1" \
      --dimensions "Name=DBInstanceIdentifier,Value=$instance" --start-time "$from" --end-time "$to" \
      --period 300 --statistics "$2" --output json
  }
  if balance="$(metric CPUCreditBalance Minimum)" && surplus="$(metric CPUSurplusCreditBalance Maximum)"; then
    credits="$(jq -n --arg instance "$instance" --argjson balance "$balance" --argjson surplus "$surplus" '
      ([$balance.Datapoints[].Minimum] | min) as $min | ([$surplus.Datapoints[].Maximum] | max) as $max
      | {instance: $instance, min_balance: $min, max_surplus: $max,
         exhausted: (if $min == null then null else $min <= 0 or ($max // 0) > 0 end)}')"
  else
    echo "CPU credits could not be read; the report keeps the verdict without them" >&2
    credits=null
  fi
  jq --argjson credits "$credits" '.cpu_credits = $credits' "$report" >"$report.new"
  mv "$report.new" "$report"
  exit 0
fi

ssm_run="$root/infra/scripts/ssm-run.sh"
url=https://api.staging.sereno.finance/readyz
dir=/run/sereno-migration-drill
helper="$dir/migration-drill-host.sh"
seconds=600
mkdir -p "$out"

host="$("$here/host-id.sh" staging)"

work="$(mktemp -d)"
pids=()
finish() {
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  "$ssm_run" "$host" 300 "$helper cleanup; code=\$?; rm -rf $dir; exit \$code" >&2 ||
    echo "the drill's schema could not be dropped on $host" >&2
  rm -rf "$work"
}
trap finish EXIT

# tar gives the host's directory this one's mode.
mkdir -m 700 "$work/payload"
cp "$here/migration-drill-host.sh" "$root/tests/migration-drill/"*.sql "$root/crates/store/rds-ca.pem" "$work/payload/"
payload="$(tar -czf - -C "$work/payload" . | base64 | tr -d '\n' | fold -w 76)"
"$ssm_run" "$host" 900 "rm -rf $dir && mkdir -m 700 $dir && base64 -d <<'PAYLOAD' | tar -xz --no-same-owner -C $dir
$payload
PAYLOAD
$helper prepare" >"$out/prepare.log" 2>&1 || { echo "the host could not be prepared (see prepare.log); no load ran" >&2; exit 1; }
# Every two minutes a task of RDS's own takes the instance's CPU, for a second at a steady pace and for up to six
# after a million rows are written at once. Seeding is no part of a release: two of its rounds pass first.
sleep 240

started="$(date +%s)"
"$ssm_run" "$host" $((seconds + 300)) "$helper pgbench $seconds" >"$out/pgbench.log" 2>"$out/pgbench.err" &
pgbench=$!
pids+=("$pgbench")

load() { oha -z "$1" -q 200 -w --no-tui --output-format json "${@:2}" "$url" 2>>"$out/oha.err"; }
load 1m >"$out/baseline.json" || true
rm -f "$out/load.db"
load 9m --db-url "$out/load.db" >"$out/load.json" &
under_load=$!
pids+=("$under_load")
# This oha opens its own 50 connections. One whose handshake loses a packet on the way takes 3 to 6 seconds, which
# the p99 of the load counts but the migrations did not cause.
sleep 15

migrations_started="$(date +%s)"
migrations_exit=0
"$ssm_run" "$host" 900 "$helper migrate" >"$out/migrations.log" 2>&1 || migrations_exit=$?
migrations_finished="$(date +%s)"

wait "$under_load" || true
load_finished="$(date +%s)"
wait "$pgbench" || true
pgbench_finished="$(date +%s)"
pids=()

# json <file>: the one JSON object the file holds, or null.
json() {
  local value
  value="$(jq -cs 'if length == 1 and (.[0] | type) == "object" then .[0] else null end' "$1" 2>/dev/null)" || value=null
  echo "${value:-null}"
}
# The latency of every answer in flight while the migrations ran, as one JSON array (null without oha's record).
# oha stores each request's start and end in seconds from its own start, which it records as whole epoch seconds
# in run, and the window's ends are whole seconds too, so it is widened by a second on each side.
if [ -s "$out/load.db" ] && sqlite3 -readonly "$out/load.db" "SELECT duration FROM oha
  WHERE run + \"end\" + 1 > $migrations_started AND run + start < $migrations_finished + 1" >"$work/during-migrations.txt"; then
  jq -sc . "$work/during-migrations.txt" >"$work/during-migrations.json"
else
  echo null >"$work/during-migrations.json"
fi
jq -n --argjson baseline "$(json "$out/baseline.json")" --argjson load "$(json "$out/load.json")" \
  --slurpfile during_migrations "$work/during-migrations.json" --rawfile pgbench "$out/pgbench.log" \
  --argjson migrations "$(jq -n --argjson exit "$migrations_exit" --argjson started "$migrations_started" \
    --argjson finished "$migrations_finished" '{exit: $exit, started: $started, finished: $finished}')" \
  --argjson times "$(jq -n --argjson started "$started" --argjson load "$load_finished" --argjson pgbench "$pgbench_finished" \
    '{started: $started, load_finished: $load, pgbench_finished: $pgbench}')" \
  '{baseline: $baseline, load: $load, during_migrations: $during_migrations[0],
    pgbench: (if $pgbench == "" then null else $pgbench end), migrations: $migrations, times: $times}' |
  jq -f "$here/jq/migration-drill.jq" >"$report"
jq -c . "$report"
jq -e .passed "$report" >/dev/null

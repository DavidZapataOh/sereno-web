#!/usr/bin/env bats
# The migration drill: jq/migration-drill.jq's verdict over oha's and pgbench's recorded output, the host's side
# (migration-drill-host.sh) against fake psql, pgbench, dnf and aws, migration-drill.sh end to end against the
# fake host (fake-host.bash) and a fake oha, the guards that keep the drill's migrations out of the
# application's, and the workflow's shape.

bats_require_minimum_version 1.5.0

setup() {
  load fake-host
  root="$(cd "$BATS_TEST_DIRNAME/../../.." && pwd)"
  deploy="$root/scripts/deploy"
  drill_sql="$root/tests/migration-drill"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  verdict="$deploy/jq/migration-drill.jq"
  workflow="$root/.github/workflows/migration-drill.yml"
}

# report [jq expression applied to the passing input] [jq args]: the verdict over the recorded output of a drill
# that passes (oha-ok.json for both runs, the load's p99 at 1.5 times the baseline's, 200 answers in flight
# during the migrations between 10 and 29.9 ms, pgbench-passed.txt, the migrations done inside the load), changed
# by the expression.
report() {
  local change="${1:-.}"
  shift || true
  jq -n --slurpfile ok "$fixtures/oha-ok.json" --rawfile pgbench "$fixtures/pgbench-passed.txt" '{
      baseline: $ok[0],
      load: ($ok[0] | .latencyPercentiles.p99 *= 1.5),
      during_migrations: [range(0; 200) | 0.01 + . * 0.0001],
      pgbench: $pgbench,
      migrations: {exit: 0, started: 1795100060, finished: 1795100250},
      times: {started: 1795100000, load_finished: 1795100602, pgbench_finished: 1795100610}
    }' | jq -c "$change" | jq -c -f "$verdict" "$@"
}

# --- jq/migration-drill.jq ---

@test "verdict: no 5xx, p99 under twice the first minute's and a clean pgbench pass" {
  run report

  [ "$status" -eq 0 ]
  jq -e '.passed == true and .failures == []' <<<"$output"
  jq -e '.p99_ms == {baseline: 25.454, load: 38.182, migrations: 29.8} and .p99_ratio == 1.5' <<<"$output"
  jq -e '.slowest_ms == {baseline: 28.387, load: 28.387, migrations: 29.9}' <<<"$output"
  jq -e '.limits == {p99_factor: 2, slowest_ms_max: 1000}' <<<"$output"
  jq -e '.responses == {total: 1002, by_status: {"200": 1002}, errors_5xx: 0, no_answer: 0, during_migrations: 200}' <<<"$output"
  jq -e '.pgbench == {exit: 0, processed: 890944, failed: 0, late: 0, aborted: 0, tps: 14854.626010}' <<<"$output"
  jq -e '.migrations == {exit: 0, started: 1795100060, finished: 1795100250, seconds: 190}' <<<"$output"
}

@test "verdict: p99 must stay strictly under twice the baseline" {
  run report '.load.latencyPercentiles.p99 = .baseline.latencyPercentiles.p99 * 1.99'
  jq -e '.passed == true' <<<"$output"

  run report '.load.latencyPercentiles.p99 = .baseline.latencyPercentiles.p99 * 2'
  jq -e '.passed == false and .p99_ratio == 2' <<<"$output"
  jq -e '.failures == ["p99 under load 50.909 ms, not under twice the first minute'"'"'s 25.454 ms"]' <<<"$output"
}

@test "verdict: the limits can be given" {
  run report '.load.latencyPercentiles.p99 = .baseline.latencyPercentiles.p99 * 2.5' --argjson p99_factor 3
  jq -e '.passed == true and .limits == {p99_factor: 3, slowest_ms_max: 1000}' <<<"$output"

  run report '.during_migrations += [1.5]' --argjson slowest_ms_max 2000
  jq -e '.passed == true and .limits == {p99_factor: 2, slowest_ms_max: 2000}' <<<"$output"
}

@test "verdict: p99 while the migrations run must stay strictly under twice the baseline, in any order" {
  run report '.during_migrations = ([range(0; 198) | 0.01] + [.baseline.latencyPercentiles.p99 * 1.99 | ., .] | reverse)'
  jq -e '.passed == true and .p99_ms.migrations == 50.654' <<<"$output"

  run report '.during_migrations = ([range(0; 198) | 0.01] + [.baseline.latencyPercentiles.p99 * 2 | ., .] | reverse)'
  jq -e '.passed == false and .p99_ms.migrations == 50.909 and .slowest_ms.migrations == 50.909' <<<"$output"
  jq -e '.failures == ["p99 while the migrations ran 50.909 ms, not under twice the first minute'"'"'s 25.454 ms"]' <<<"$output"
}

@test "verdict: an answer blocked for a second while the migrations run fails the drill, though the p99 hides it" {
  run report '.during_migrations += [3]'
  jq -e '.passed == false and .p99_ms.migrations == 29.8 and .slowest_ms.migrations == 3000' <<<"$output"
  jq -e '.responses.during_migrations == 201' <<<"$output"
  jq -e '.failures == ["slowest answer while the migrations ran 3000 ms, not under 1000 ms"]' <<<"$output"

  run report '.during_migrations += [1]'
  jq -e '.passed == false and .slowest_ms.migrations == 1000' <<<"$output"

  run report '.during_migrations += [0.999]'
  jq -e '.passed == true and .slowest_ms.migrations == 999' <<<"$output"
}

@test "verdict: one retransmitted answer while the migrations run, slower than any in the first minute, still passes" {
  run report '.during_migrations += [0.23]'
  jq -e '.passed == true and .slowest_ms == {baseline: 28.387, load: 28.387, migrations: 230}' <<<"$output"
}

@test "verdict: no latency recorded while the migrations ran fails the drill" {
  run report '.during_migrations = null'
  jq -e '.passed == false and .p99_ms.migrations == null and .slowest_ms.migrations == null' <<<"$output"
  jq -e '.failures == ["no latency was recorded while the migrations ran"]' <<<"$output"

  run report '.during_migrations = []'
  jq -e '.passed == false and .responses.during_migrations == 0' <<<"$output"
  jq -e '.failures == ["no request was answered while the migrations ran"]' <<<"$output"

  # The first minute's slowest is recorded, not judged.
  run report '.baseline.summary.slowest = null'
  jq -e '.passed == true and .slowest_ms.baseline == null' <<<"$output"
}

@test "verdict: one 5xx, in the first minute or under load, fails the drill" {
  run report ".load = $(jq -c . "$fixtures/oha-5xx.json")"
  jq -e '.passed == false and .responses.errors_5xx == 1 and .responses.by_status == {"200": 1001, "503": 1}' <<<"$output"
  jq -e '.failures == ["1 responses were 5xx"]' <<<"$output"

  run report ".baseline = $(jq -c '.latencyPercentiles.p99 = 0.025' "$fixtures/oha-5xx.json")"
  jq -e '.passed == false and .responses.errors_5xx == 1' <<<"$output"
}

@test "verdict: a request that got no answer fails the drill like a 5xx" {
  run report '.load.errorDistribution = {"operation timed out": 2}'

  jq -e '.passed == false and .responses.no_answer == 2 and .responses.total == 1004' <<<"$output"
  jq -e '.failures == ["2 requests got no answer: {\"operation timed out\":2}"]' <<<"$output"
}

@test "verdict: a run with no answers at all has no p99 and fails" {
  run report ".baseline = $(jq -c . "$fixtures/oha-refused.json")"

  jq -e '.passed == false and .p99_ms.baseline == null and .responses.no_answer == 61' <<<"$output"
  jq -e '.failures | index("the first minute has no p99") != null' <<<"$output"
}

@test "verdict: oha's output missing fails the drill" {
  run report '.load = null'
  jq -e '.passed == false and (.failures | index("oha gave no result under load") != null)' <<<"$output"

  run report '.baseline = null'
  jq -e '.passed == false and (.failures | index("oha gave no result for the first minute") != null)' <<<"$output"
}

@test "verdict: pgbench clients aborted fail the drill, though pgbench counts no failed transaction" {
  run report ".pgbench = $(jq -Rs . "$fixtures/pgbench-aborted.txt")"

  jq -e '.passed == false and .pgbench == {exit: 2, processed: 47095, failed: 0, late: null, aborted: 8, tps: 15707.281248}' <<<"$output"
  jq -e '.failures == ["pgbench exited 2 with 8 clients aborted"]' <<<"$output"
}

@test "verdict: pgbench that could not start fails the drill" {
  run report '.pgbench = "pgbench: error: connection to server at \"10.0.1.20\", port 5432 failed: FATAL:  PAM authentication failed for user \"migrator\"\npgbench exited 1\n"'

  jq -e '.passed == false and .pgbench == {exit: 1, processed: null, failed: null, late: null, aborted: 0, tps: null}' <<<"$output"
  jq -e '.failures == ["pgbench exited 1 with 0 clients aborted"]' <<<"$output"
}

@test "verdict: failed pgbench transactions fail the drill" {
  run report '.pgbench |= sub("number of failed transactions: 0 \\(0.000%\\)"; "number of failed transactions: 3 (0.000%)")'

  jq -e '.passed == false and .pgbench.failed == 3' <<<"$output"
  jq -e '.failures == ["pgbench had 3 failed transactions"]' <<<"$output"
}

@test "verdict: writes held up for a second fail the drill, whether pgbench sent them late or not at all" {
  run report '.pgbench |= sub("latency limit: 0/"; "latency limit: 8/")'
  jq -e '.passed == false and .failures == ["8 of pgbench'"'"'s transactions took over a second or were skipped for it"]' <<<"$output"
  run report '.pgbench |= sub("skipped: 0 \\(0.000%\\)"; "skipped: 3800 (3.167%)") | .pgbench |= sub("latency limit: 0/"; "latency limit: 8/")'
  jq -e '.passed == false and .pgbench.late == 3808' <<<"$output"
}

@test "verdict: pgbench without its latency limit fails the drill" {
  run report '.pgbench |= sub("number of transactions above[^\n]*\n"; "")'
  jq -e '.passed == false and .failures == ["pgbench did not count its late transactions"]' <<<"$output"
}

@test "verdict: a writer that fell behind its 200 transactions a second fails the drill" {
  run report '.pgbench |= sub("tps = [0-9.]+"; "tps = 189.9")'
  jq -e '.passed == false and .failures == ["pgbench wrote 189.9 transactions a second, not at least 190"]' <<<"$output"
  run report '.pgbench |= sub("tps = [0-9.]+"; "tps = 190.0")'
  jq -e '.passed == true' <<<"$output"
}

@test "verdict: pgbench without its summary or its exit status fails the drill" {
  run report '.pgbench |= sub("pgbench exited 0\n"; "")'
  jq -e '.passed == false and .pgbench.exit == null' <<<"$output"
  jq -e '.failures == ["pgbench gave no exit status"]' <<<"$output"

  run report '.pgbench = null'
  jq -e '.passed == false and .pgbench.processed == null' <<<"$output"

  run report '.pgbench |= sub("number of transactions actually processed: 890944"; "number of transactions actually processed: 0")'
  jq -e '.passed == false and (.failures == ["pgbench processed no transaction"])' <<<"$output"
}

@test "verdict: migrations that fail, or end after the load, fail the drill" {
  run report '.migrations.exit = 1'
  jq -e '.passed == false and .failures == ["the migrations failed (exit 1)"]' <<<"$output"

  run report '.migrations.finished = 1795100603'
  jq -e '.passed == false and .failures == ["the migrations ended 1 s after the load: they did not run under it"]' <<<"$output"

  run report '.migrations.finished = 1795100602'
  jq -e '.passed == true' <<<"$output"

  run report '.times.pgbench_finished = 1795100240'
  jq -e '.passed == false and .failures == ["the migrations ended 10 s after pgbench: they did not run under it"]' <<<"$output"
}

# --- migration-drill-host.sh ---

# A host with fake dnf, aws, psql and pgbench in front of PATH; psql and pgbench log their argv and the libpq
# environment they get, record the password file's directory in $PGPASS_DIRS, and fail when $FAIL_ON names the
# file they are given.
host() {
  local env="${1:-staging}"
  hostbin="$BATS_TEST_TMPDIR/hostbin" etc="$BATS_TEST_TMPDIR/etc" work="$BATS_TEST_TMPDIR/drill"
  export HOST_LOG="$BATS_TEST_TMPDIR/host.log"
  mkdir -p "$hostbin" "$etc" "$work"
  : >"$HOST_LOG"
  # The services' file as the host module writes it: no AWS_REGION, which the host's CLI takes from IMDS.
  printf 'DATABASE_HOST=sereno-staging.abc.us-east-1.rds.amazonaws.com\nDATABASE_PORT=5432\nDATABASE_NAME=sereno\nOTHER=a b "c"\n' >"$etc/env"
  printf 'SERENO_ENV=%s\nARTIFACTS_BUCKET=sereno-artifacts-111111111111\n' "$env" >"$etc/deploy.env"
  cp "$deploy/migration-drill-host.sh" "$drill_sql"/*.sql "$work/"
  echo "ca" >"$work/rds-ca.pem"
  cat >"$hostbin/dnf" <<'EOF'
#!/usr/bin/env bash
echo "dnf $*" >>"$HOST_LOG"
EOF
  cat >"$hostbin/aws" <<'EOF'
#!/usr/bin/env bash
echo "aws $*" >>"$HOST_LOG"
echo "sereno-staging.abc.us-east-1.rds.amazonaws.com:5432/?Action=connect&DBUser=migrator&X-Amz-Signature=a\\b"
EOF
  for tool in psql pgbench; do
    cat >"$hostbin/$tool" <<'EOF'
#!/usr/bin/env bash
name="$(basename "$0")"
[ "$*" != --version ] || { echo "$name (PostgreSQL) 18.7"; exit 0; }
echo "$name $* | $PGHOST $PGPORT $PGDATABASE $PGUSER $PGSSLMODE $(basename "$PGSSLROOTCERT") ${PGOPTIONS:-} | $(cat "$PGPASSFILE") $(stat -c %a "$PGPASSFILE" 2>/dev/null || stat -f %Lp "$PGPASSFILE")" >>"$HOST_LOG"
dirname "$PGPASSFILE" >>"$PGPASS_DIRS"
for arg in "$@"; do
  [ -n "${FAIL_ON:-}" ] && [[ "$arg" == *"$FAIL_ON"* ]] && { echo "ERROR: canceling statement due to lock timeout" >&2; exit 3; }
done
[ "$name" = pgbench ] && cat "$PGBENCH_OUTPUT"
exit 0
EOF
  done
  chmod +x "$hostbin"/*
  export PATH="$hostbin:$PATH" SERENO_ETC="$etc" PGBENCH_OUTPUT="$BATS_TEST_TMPDIR/pgbench.out" PGPASS_DIRS="$BATS_TEST_TMPDIR/pgpass-dirs"
  sed '$d' "$fixtures/pgbench-passed.txt" >"$PGBENCH_OUTPUT"
}

@test "host: prepare installs the PostgreSQL 18 client and seeds the drill's table as migrator over verified TLS" {
  host

  run --separate-stderr "$work/migration-drill-host.sh" prepare

  [ "$status" -eq 0 ]
  grep -qx 'dnf install -y -q postgresql18 postgresql18-contrib' "$HOST_LOG"
  grep -qx 'aws rds generate-db-auth-token --hostname sereno-staging.abc.us-east-1.rds.amazonaws.com --port 5432 --username migrator' "$HOST_LOG"
  line="$(grep '^psql ' "$HOST_LOG")"
  [[ "$line" == "psql -X -q -v ON_ERROR_STOP=1 -f $work/seed.sql | sereno-staging.abc.us-east-1.rds.amazonaws.com 5432 sereno migrator verify-full rds-ca.pem -c lock_timeout=3s -c statement_timeout=10min | "* ]]
  # libpq's password file, private, with ':' and '\' escaped; never in argv.
  [[ "$line" == *' | *:*:*:migrator:sereno-staging.abc.us-east-1.rds.amazonaws.com\:5432/?Action=connect&DBUser=migrator&X-Amz-Signature=a\\b 600' ]]
  run ! grep -q 'X-Amz-Signature' <(grep -v '^psql ' "$HOST_LOG" | grep -v '^aws ')
}

@test "host: pgbench writes 200 transactions a second with 8 clients for the given seconds and reports how it exited" {
  host

  run --separate-stderr "$work/migration-drill-host.sh" pgbench 600

  [ "$status" -eq 0 ]
  [[ "$(grep '^pgbench ' "$HOST_LOG")" == "pgbench -n -c 8 -R 200 -L 1000 -T 600 -f $work/drill_write.sql | sereno-staging.abc.us-east-1.rds.amazonaws.com 5432 sereno migrator verify-full rds-ca.pem  | "* ]]
  [ "$(tail -1 <<<"$output")" = "pgbench exited 0" ]
  grep -q '^number of failed transactions: 0' <<<"$output"
}

@test "host: pgbench's failure is reported, not hidden" {
  host
  export FAIL_ON=drill_write.sql

  run --separate-stderr "$work/migration-drill-host.sh" pgbench 600

  [ "$status" -eq 3 ]
  [ "$(tail -1 <<<"$output")" = "pgbench exited 3" ]
  [[ "$output" == *"lock timeout"* ]]
}

@test "host: migrate applies the drill's migrations in order with the runner's session limits" {
  host

  run --separate-stderr "$work/migration-drill-host.sh" migrate

  [ "$status" -eq 0 ]
  [ "$(grep '^psql ' "$HOST_LOG" | sed 's/ | .*//')" = "$(printf 'psql -X -q -v ON_ERROR_STOP=1 -f %s\n' \
    "$work/0001_add_column.up.sql" "$work/0002_concurrent_index.up.sql" "$work/0003_backfill.up.sql")" ]
  [ "$(grep -c -- '-c lock_timeout=3s -c statement_timeout=10min' "$HOST_LOG")" -eq 3 ]
  [ "$(grep -c '^applied ' <<<"$output")" -eq 3 ]
}

@test "host: migrate stops at the first migration that fails" {
  host
  export FAIL_ON=0002_concurrent_index

  run --separate-stderr "$work/migration-drill-host.sh" migrate

  [ "$status" -eq 1 ]
  [ "$(grep -c '^psql ' "$HOST_LOG")" -eq 2 ]
  [[ "$stderr" == *"0002_concurrent_index.up.sql failed"* ]]
}

@test "host: cleanup stops pgbench and drops the drill's schema" {
  host
  cat >"$hostbin/pkill" <<'EOF'
#!/usr/bin/env bash
echo "pkill $*" >>"$HOST_LOG"
exit 1
EOF
  chmod +x "$hostbin/pkill"

  run --separate-stderr "$work/migration-drill-host.sh" cleanup

  [ "$status" -eq 0 ]
  grep -qx 'pkill -x pgbench' "$HOST_LOG"
  [[ "$(grep '^psql ' "$HOST_LOG")" == 'psql -X -q -v ON_ERROR_STOP=1 -c DROP SCHEMA IF EXISTS drill CASCADE | '* ]]
}

@test "host: the token's password file and its directory are gone when each step ends, however it ends" {
  host

  for step in prepare "pgbench 600" migrate cleanup; do
    : >"$PGPASS_DIRS"
    run --separate-stderr "$work/migration-drill-host.sh" $step
    [ "$status" -eq 0 ]
    [ "$(sort -u "$PGPASS_DIRS" | grep -c .)" -eq 1 ] || { echo "$step: no single password file directory"; false; }
    dir="$(cat "$PGPASS_DIRS" | head -1)"
    [ ! -e "$dir" ] || { echo "$step left $dir behind"; false; }
    [[ "$dir" != "$work"* ]]
  done

  export FAIL_ON=0002_concurrent_index
  : >"$PGPASS_DIRS"
  run --separate-stderr "$work/migration-drill-host.sh" migrate
  [ "$status" -eq 1 ]
  [ ! -e "$(head -1 "$PGPASS_DIRS")" ]
  [ -z "$(find "$work" -name 'pgpass*')" ]
}

@test "host: nothing runs outside staging" {
  host prod

  for step in prepare "pgbench 600" migrate cleanup; do
    run --separate-stderr "$work/migration-drill-host.sh" $step
    [ "$status" -eq 2 ] || { echo "ran $step in prod"; false; }
  done
  [ ! -s "$HOST_LOG" ]
}

@test "host: bad arguments" {
  host

  for args in "" "pgbench" "pgbench ten" "migrate now" "drop"; do
    run "$work/migration-drill-host.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted '$args'"; false; }
  done
  [ ! -s "$HOST_LOG" ]
}

# --- migration-drill.sh ---

# The staging host: the unpack-and-prepare command, pgbench (answers the recorded output), the migrations and
# the cleanup (run for real against $PAYLOAD, with the host's side as true, or false when $CLEANUP_FAILS), each
# logged to $COMMANDS by fake-host. A fake oha logs its arguments and prints $OHA_BASELINE for the first minute and
# $OHA_LOAD for the rest; given --db-url, it stores answers as oha does: 100 of 20 ms over a minute from 30 s before
# it was called, and one of 5 s starting $OHA_SLOW_AT seconds in when that is set.
drill_host() {
  fake_host staging
  export OHA_BASELINE="$fixtures/oha-ok.json" OHA_LOAD="$BATS_TEST_TMPDIR/load.json" PAYLOAD="$BATS_TEST_TMPDIR/payload"
  jq '.latencyPercentiles.p99 *= 1.5' "$fixtures/oha-ok.json" >"$OHA_LOAD"
  cat >"$FAKE_RUN" <<'EOF'
#!/usr/bin/env bash
case "$1" in
  *"base64 -d"*)
    # The unpacking runs for real, into $PAYLOAD; the last line (prepare) is the host's.
    bash -c "$(sed '$d' <<<"${1//\/run\/sereno-migration-drill/$PAYLOAD}")" || { fake-invocation 1; exit; }
    cp -Rp "$PAYLOAD" "$PAYLOAD.unpacked"
    [ -n "${PREPARE_FAILS:-}" ] && fake-invocation 1 || fake-invocation 0 ;;
  *" pgbench 600") printf '%s\n' "$(cat "$PGBENCH_FIXTURE")" >"$BATS_TEST_TMPDIR/pgbench.out"; fake-invocation 0 "$BATS_TEST_TMPDIR/pgbench.out" ;;
  *" migrate") [ -n "${MIGRATE_FAILS:-}" ] && fake-invocation 1 || fake-invocation 0 ;;
  *"migration-drill-host.sh cleanup"*)
    command="${1//\/run\/sereno-migration-drill\/migration-drill-host.sh cleanup/${CLEANUP_FAILS:+false}${CLEANUP_FAILS:-true}}"
    code=0
    bash -c "${command//\/run\/sereno-migration-drill/$PAYLOAD}" || code=$?
    fake-invocation "$code" ;;
  *) fake-invocation 0 ;;
esac
EOF
  cat >"$fakes/oha" <<'EOF'
#!/usr/bin/env bash
echo "oha $*" >>"$CALLS"
db= previous=
for arg in "$@"; do [ "$previous" = --db-url ] && db="$arg"; previous="$arg"; done
if [ -n "$db" ]; then
  run=$(($(date +%s) - 30))
  sqlite3 "$db" "CREATE TABLE oha (url TEXT NOT NULL, start REAL NOT NULL, start_latency_correction REAL, end REAL NOT NULL,
      duration REAL NOT NULL, status INTEGER NOT NULL, len_bytes INTEGER NOT NULL, run INTEGER NOT NULL);
    WITH RECURSIVE r(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM r WHERE i < 99)
    INSERT INTO oha SELECT 'https://api.staging.sereno.finance/readyz', i * 0.6, NULL, i * 0.6 + 0.02, 0.02, 200, 18, $run FROM r;"
  [ -z "${OHA_SLOW_AT:-}" ] || sqlite3 "$db" \
    "INSERT INTO oha VALUES ('https://api.staging.sereno.finance/readyz', $OHA_SLOW_AT, NULL, $OHA_SLOW_AT + 5, 5, 200, 18, $run)"
fi
case "$*" in
  *"-z 1m "*) cat "$OHA_BASELINE" ;;
  *) cat "$OHA_LOAD" ;;
esac
EOF
  # The drill's own waits are logged among the host's commands; ssm-run.sh's polls are not.
  printf '#!/bin/sh\ncase "$1" in 15 | 240) echo "sleep $1" >>"$COMMANDS" ;; esac\n' >"$fakes/sleep"
  chmod +x "$FAKE_RUN" "$fakes/oha" "$fakes/sleep"
  export PGBENCH_FIXTURE="$fixtures/pgbench-passed.txt"
}

@test "drill script: migrations under load with no 5xx pass, and the report is kept" {
  drill_host

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 0 ]
  jq -e '.passed == true and .p99_ratio == 1.5 and .pgbench.processed == 890944' "$BATS_TEST_TMPDIR/out/report.json"
  jq -e '.p99_ms.migrations == 20 and .slowest_ms.migrations == 20 and .responses.during_migrations > 0' "$BATS_TEST_TMPDIR/out/report.json"
  [ "$(jq -c . "$BATS_TEST_TMPDIR/out/report.json")" = "$output" ]
  jq -e '.times | (.started <= .load_finished) and (.load_finished <= .pgbench_finished)' "$BATS_TEST_TMPDIR/out/report.json"
  d=/run/sereno-migration-drill
  [ "$(grep -c . "$COMMANDS" | tr -d ' ')" -ge 4 ]
  [[ "$(head -1 "$COMMANDS")" == "rm -rf $d && mkdir -m 700 $d && base64 -d <<'PAYLOAD' | tar -xz --no-same-owner -C $d" ]]
  grep -qx "$d/migration-drill-host.sh prepare" "$COMMANDS"
  grep -qx "$d/migration-drill-host.sh pgbench 600" "$COMMANDS"
  # The seeded table settles before anything is measured.
  seeded="$(grep -nx "$d/migration-drill-host.sh prepare" "$COMMANDS" | cut -d: -f1)"
  settled="$(grep -nx 'sleep 240' "$COMMANDS" | cut -d: -f1)"
  measured="$(grep -nx "$d/migration-drill-host.sh pgbench 600" "$COMMANDS" | cut -d: -f1)"
  [ "$seeded" -lt "$settled" ] && [ "$settled" -lt "$measured" ]
  # The load opens its connections before the migrations start.
  waited="$(grep -nx 'sleep 15' "$COMMANDS" | cut -d: -f1)"
  migrated="$(grep -nx "$d/migration-drill-host.sh migrate" "$COMMANDS" | cut -d: -f1)"
  [ "$waited" -lt "$migrated" ]
  [ "$(tail -1 "$COMMANDS")" = "$d/migration-drill-host.sh cleanup; code=\$?; rm -rf $d; exit \$code" ]
  [ ! -e "$PAYLOAD" ]
  grep -qx 'oha -z 1m -q 200 -w --no-tui --output-format json https://api.staging.sereno.finance/readyz' "$CALLS"
  grep -qx "oha -z 9m -q 200 -w --no-tui --output-format json --db-url $BATS_TEST_TMPDIR/out/load.db https://api.staging.sereno.finance/readyz" "$CALLS"
}

@test "drill script: only answers in flight while the migrations ran count as theirs" {
  drill_host
  for before_or_after in 0 500; do
    export OHA_SLOW_AT=$before_or_after
    run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"
    [ "$status" -eq 0 ] || { echo "the answer at $OHA_SLOW_AT s counted"; false; }
    jq -e '.slowest_ms.migrations == 20' "$BATS_TEST_TMPDIR/out/report.json"
  done

  export OHA_SLOW_AT=28
  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"
  [ "$status" -eq 1 ]
  jq -e '.passed == false and .slowest_ms.migrations == 5000' "$BATS_TEST_TMPDIR/out/report.json"
}

@test "drill script: the host's directory goes even when its cleanup fails" {
  drill_host
  export CLEANUP_FAILS=1

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 0 ]
  [ ! -e "$PAYLOAD" ]
  [[ "$stderr" == *"the drill's schema could not be dropped"* ]]
}

@test "drill script: the host gets the drill's SQL, its own side and the RDS CA bundle, nothing else" {
  drill_host

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  unpacked="$PAYLOAD.unpacked"
  [ "$(cd "$unpacked" && find . -type f | sort | paste -sd' ' -)" = \
    "./0001_add_column.up.sql ./0002_concurrent_index.up.sql ./0003_backfill.up.sql ./drill_write.sql ./migration-drill-host.sh ./rds-ca.pem ./seed.sql" ]
  cmp "$unpacked/rds-ca.pem" "$root/crates/store/rds-ca.pem"
  cmp "$unpacked/0003_backfill.up.sql" "$drill_sql/0003_backfill.up.sql"
  [ -x "$unpacked/migration-drill-host.sh" ]
  [ "$(stat -c %a "$unpacked" 2>/dev/null || stat -f %Lp "$unpacked")" = 700 ]
}

@test "drill script: aborted pgbench clients fail the drill, and the host is cleaned" {
  drill_host
  export PGBENCH_FIXTURE="$fixtures/pgbench-aborted.txt"

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  jq -e '.passed == false and .pgbench.aborted == 8' <<<"$output"
  [[ "$(tail -1 "$COMMANDS")" == "/run/sereno-migration-drill/migration-drill-host.sh cleanup;"* ]]
}

@test "drill script: failed migrations fail the drill" {
  drill_host
  export MIGRATE_FAILS=1

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  jq -e '.passed == false and .migrations.exit == 1' "$BATS_TEST_TMPDIR/out/report.json"
}

@test "drill script: a host that cannot be prepared stops the drill before any load" {
  drill_host
  export PREPARE_FAILS=1

  run --separate-stderr "$deploy/migration-drill.sh" run "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  [ "$(grep -c '^oha ' "$CALLS")" -eq 0 ]
  [ "$(grep -c 'pgbench 600\|migrate$' "$COMMANDS")" -eq 0 ]
  [[ "$(tail -1 "$COMMANDS")" == "/run/sereno-migration-drill/migration-drill-host.sh cleanup;"* ]]
}

@test "drill script: bad arguments" {
  drill_host

  for args in "" "run" "drill out" "run out extra"; do
    run "$deploy/migration-drill.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted '$args'"; false; }
  done
  [ ! -s "$CALLS" ]
}

# --- migration-drill.sh credits ---

# A fake CloudWatch: get-metric-statistics answers $CREDITS_BALANCE for CPUCreditBalance and $CREDITS_SURPLUS
# for CPUSurplusCreditBalance, as Datapoints of the statistic asked for.
credits_aws() {
  fake_host staging
  cat >"$fakes/aws" <<'EOF'
#!/usr/bin/env bash
printf 'aws %s\n' "$*" >>"$CALLS"
[ -z "${CLOUDWATCH_DENIED:-}" ] || { echo "An error occurred (AccessDenied) when calling the GetMetricStatistics operation" >&2; exit 254; }
arg() { local name="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$name" ] && { echo "$2"; return; }; shift; done; }
case "$(arg --metric-name "$@")" in
  CPUCreditBalance) values="$CREDITS_BALANCE" ;;
  CPUSurplusCreditBalance) values="$CREDITS_SURPLUS" ;;
esac
jq -n --arg stat "$(arg --statistics "$@")" --arg label "$(arg --metric-name "$@")" --argjson values "$values" \
  '{Label: $label, Datapoints: [$values | to_entries[] | {Timestamp: "2026-11-20T15:0\(.key):00+00:00", ($stat): .value, Unit: "Count"}]}'
EOF
  chmod +x "$fakes/aws"
  mkdir -p "$BATS_TEST_TMPDIR/out"
  report >"$BATS_TEST_TMPDIR/out/report.json"
}

@test "credits: a balance that reaches zero is noted as exhausted, and the verdict stays" {
  credits_aws
  export CREDITS_BALANCE='[40.5, 3.2, 0]' CREDITS_SURPLUS='[0, 0, 6.1]'

  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 0 ]
  jq -e '.passed == true and .cpu_credits == {instance: "sereno-staging", min_balance: 0, max_surplus: 6.1, exhausted: true}' \
    "$BATS_TEST_TMPDIR/out/report.json"
  grep -q 'cloudwatch get-metric-statistics --namespace AWS/RDS --metric-name CPUCreditBalance --dimensions Name=DBInstanceIdentifier,Value=sereno-staging --start-time 2026-11-19T14:48:20Z --end-time 2026-11-19T15:08:30Z --period 300 --statistics Minimum' "$CALLS"
  grep -q 'metric-name CPUSurplusCreditBalance .* --statistics Maximum' "$CALLS"

  # A balance at zero is exhausted even before any surplus shows.
  export CREDITS_BALANCE='[5, 0]' CREDITS_SURPLUS='[0, 0]'
  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"
  jq -e '.cpu_credits.exhausted == true and .cpu_credits.max_surplus == 0' "$BATS_TEST_TMPDIR/out/report.json"
}

@test "credits: credits left are not exhausted" {
  credits_aws
  export CREDITS_BALANCE='[40.5, 12]' CREDITS_SURPLUS='[0, 0]'

  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"

  jq -e '.cpu_credits == {instance: "sereno-staging", min_balance: 12, max_surplus: 0, exhausted: false}' "$BATS_TEST_TMPDIR/out/report.json"
}

@test "credits: no datapoints, or no access, leave them unknown without failing" {
  credits_aws
  export CREDITS_BALANCE='[]' CREDITS_SURPLUS='[]'

  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"
  [ "$status" -eq 0 ]
  jq -e '.passed == true and .cpu_credits.exhausted == null' "$BATS_TEST_TMPDIR/out/report.json"

  export CLOUDWATCH_DENIED=1
  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"
  [ "$status" -eq 0 ]
  jq -e '.passed == true and .cpu_credits == null' "$BATS_TEST_TMPDIR/out/report.json"
  [[ "$stderr" == *"CPU credits could not be read"* ]]
}

@test "credits: no report, no reading" {
  credits_aws
  rm "$BATS_TEST_TMPDIR/out/report.json"

  run --separate-stderr "$deploy/migration-drill.sh" credits "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  [ ! -s "$CALLS" ]
}

# --- the drill's migrations stay out of the application's ---

@test "guard: the application embeds only crates/store/migrations, where no drill object appears" {
  [ "$(grep -rn 'migrate!(' "$root/crates" "$root/services" --include='*.rs' | grep -v '^[^:]*:[0-9]*: *//' | sed 's/^[^:]*:[0-9]*://')" = \
    'pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");' ]
  grep -q 'migrate!' "$root/crates/store/src/lib.rs"
  run ! grep -rliE '\bdrill\b|drill_load' "$root/crates/store/migrations"
  [ -z "$(find "$root/crates" "$root/services" -path '*/migrations/*' -name '*drill*')" ]
}

@test "guard: every object the drill creates, changes or writes is in the drill schema" {
  for file in "$drill_sql"/*.sql; do
    # Function calls (generate_series(…)) and PL/pgSQL variables (SELECT … INTO max_id) are not objects.
    names="$(sed 's/--.*//' "$file" | grep -oiE '\b(TABLE|SCHEMA|ON|INSERT INTO|FROM|UPDATE)( IF EXISTS| IF NOT EXISTS)? +[a-z_][a-z0-9_.]*\(?' |
      awk '$NF !~ /\($/ {print $NF}' | sort -u)"
    [ -n "$names" ]
    while read -r name; do
      [[ "$name" == drill || "$name" == drill.* ]] || { echo "$(basename "$file") names $name"; false; }
    done <<<"$names"
  done
}

@test "guard: the drill's migrations follow the application's conventions" {
  for file in "$drill_sql"/0*.up.sql; do
    if [ "$(head -1 "$file")" = "-- no-transaction" ]; then
      # One statement: a concurrent index build, or one batched DO block.
      [ "$(sed 's/--.*//' "$file" | grep -cE '^(CREATE|DROP|DO|ALTER|UPDATE|INSERT)')" -eq 1 ]
    elif grep -qi concurrently "$file"; then
      echo "$(basename "$file") builds an index concurrently inside a transaction"
      false
    fi
  done
  grep -q 'CREATE INDEX CONCURRENTLY drill_load_account_idx' "$drill_sql/0002_concurrent_index.up.sql"
  run ! grep -qi 'IF NOT EXISTS' "$drill_sql/0002_concurrent_index.up.sql"
  grep -q 'COMMIT;' "$drill_sql/0003_backfill.up.sql" && grep -q '+ 5000' "$drill_sql/0003_backfill.up.sql"
}

@test "guard: squawk checks the drill's migrations in the migrations workflow" {
  migrations="$root/.github/workflows/migrations.yml"
  ruby -ryaml -e 'w = YAML.load_file(ARGV[0]); exit(w[true]["pull_request"]["paths"].include?("tests/migration-drill/**"))' "$migrations"
  ruby -ryaml -e 'w = YAML.load_file(ARGV[0]); exit(w["jobs"]["lint"]["steps"].any? { |s| s["run"].to_s.strip == "squawk tests/migration-drill/*.up.sql" })' "$migrations"
}

# --- migration-drill.yml ---

yaml() { ruby -ryaml -e "w = YAML.load_file(ARGV[0]); puts($1)" "$workflow"; }

@test "workflow: run by hand only; staging up, the drill, staging down whatever happened, and checked down" {
  [ "$(yaml 'w.fetch(true).keys.join(",")')" = workflow_dispatch ]
  [ "$(yaml 'w["permissions"].to_a.inspect')" = "[]" ]
  [ "$(yaml 'w["jobs"]["up"]["uses"]')" = ./.github/workflows/staging.yml ]
  [ "$(yaml 'w["jobs"]["up"]["with"]["action"]')" = up ]
  [ "$(yaml 'Array(w["jobs"]["drill"]["needs"]).join(",")')" = up ]
  [ "$(yaml 'w["jobs"]["down"]["uses"]')" = ./.github/workflows/staging.yml ]
  [ "$(yaml 'w["jobs"]["down"]["with"]["action"]')" = down ]
  [ "$(yaml 'Array(w["jobs"]["down"]["needs"]).sort.join(",")')" = drill,up ]
  [ "$(yaml 'w["jobs"]["down"]["if"]')" = "always() && needs.up.result != 'skipped'" ]
  [ "$(yaml 'w["jobs"]["confirm-down"]["if"]')" = "always() && needs.down.result != 'skipped'" ]
  [[ "$(yaml 'w["jobs"]["confirm-down"]["steps"].map { |s| s["run"] }.compact.join')" == *staging-status.sh* ]]
}

@test "workflow: the drill runs as github-deploy and reads CPU credits with the read-only role, whatever the verdict" {
  roles="$(yaml 'w["jobs"]["drill"]["steps"].map { |s| s.dig("with", "role-to-assume") }.compact.join(" ")')"
  [ "$roles" = 'arn:aws:iam::${{ vars.AWS_ACCOUNT_ID_STAGING }}:role/github-deploy arn:aws:iam::${{ vars.AWS_ACCOUNT_ID_STAGING }}:role/github-terraform-plan' ]
  [[ "$(yaml 'w["jobs"]["drill"]["steps"].find { |s| s["id"] == "drill" }["run"]')" == *'scripts/deploy/migration-drill.sh run "$RUNNER_TEMP/drill"'* ]]
  [ "$(yaml 'w["jobs"]["drill"]["steps"].find { |s| s["id"] == "credits" }["if"]')" = "always() && steps.drill.outcome != 'skipped'" ]
  [[ "$(yaml 'w["jobs"]["drill"]["steps"].find { |s| s["id"] == "credits" }["run"]')" == *'scripts/deploy/migration-drill.sh credits "$RUNNER_TEMP/drill"'* ]]
  [ "$(yaml 'w["jobs"]["drill"]["steps"].last["if"]')" = "always()" ]
  [ "$(yaml 'w["jobs"]["drill"]["permissions"].to_a.sort.inspect')" = '[["contents", "read"], ["id-token", "write"]]' ]
  [[ "$(yaml 'w["jobs"]["drill"]["steps"][0]["with"]["sparse-checkout"]')" == *tests/migration-drill* ]]
}

@test "workflow: the drill outlasts the 15 minutes a single-CPU runner allows, so it runs on Arm with oha for Arm" {
  [ "$(yaml 'w["jobs"]["drill"]["runs-on"]')" = ubuntu-24.04-arm ]
  [ "$(yaml 'w["jobs"]["drill"]["timeout-minutes"]')" -gt 15 ]
  install="$(yaml 'w["jobs"]["drill"]["steps"].find { |s| s["name"] == "Install oha" }["run"]')"
  [[ "$install" == *"https://github.com/hatoo/oha/releases/download/v1.16.0/oha-linux-arm64"* ]]
  [[ "$install" == *'99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39  $RUNNER_TEMP/bin/oha" | sha256sum -c -'* ]]
}

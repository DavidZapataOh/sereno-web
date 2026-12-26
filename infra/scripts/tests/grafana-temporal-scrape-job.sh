#!/usr/bin/env bash
# Runs grafana-temporal-scrape-job.sh against a fake `curl` that plays Grafana Cloud's Connections API.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../grafana-temporal-scrape-job.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin" "$work/store"
cat >"$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_ARGV_LOG"
method=GET out="" header="" url="" data="" connect="" max=""
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method="$2" && shift 2 ;;
    -o) out="$2" && shift 2 ;;
    -w) shift 2 ;;
    --connect-timeout) connect="$2" && shift 2 ;;
    --max-time) max="$2" && shift 2 ;;
    --data-binary) data="${2#@}" && shift 2 ;;
    -H)
      [[ "$2" != @* ]] || header="${2#@}"
      shift 2
      ;;
    -*) shift ;;
    *) url="$1" && shift ;;
  esac
done
printf '%s %s %s\n' "$method" "$url" "$connect/$max" >>"$FAKE_CURL_LOG"
respond() { printf '%s' "$2" >"$out"; printf '%s' "$1"; }
[ "$(cat "$header")" = "Authorization: Bearer $FAKE_CONNECTIONS_TOKEN" ] || { respond 401 '{"message":"Unauthorized"}'; exit 0; }
job=https://connections-api.example.grafana.net/api/v1/stacks/12345/metrics-endpoint/jobs/temporal-cloud
case "$method $url" in
  "GET $job")
    if [ -f "$FAKE_STORE/temporal-cloud" ]; then
      respond 200 "{\"data\":$(jq -c 'del(.bearer_token)' "$FAKE_STORE/temporal-cloud")}"
    else
      respond 404 '{"message":"not found"}'
    fi
    ;;
  "POST $job" | "PUT $job")
    if [ -n "${FAKE_WRITE_FAIL:-}" ]; then
      respond 400 '{"message":"invalid url"}'
      exit 0
    fi
    cp "$data" "$FAKE_STORE/temporal-cloud"
    respond 200 "{\"data\":$(jq -c 'del(.bearer_token)' "$data")}"
    ;;
  *) respond 404 '{"message":"not found"}' ;;
esac
FAKE
chmod +x "$work/bin/curl"

export PATH="$work/bin:$PATH"
export FAKE_CURL_LOG="$work/curl.log" FAKE_ARGV_LOG="$work/argv.log" FAKE_STORE="$work/store"
export FAKE_CONNECTIONS_TOKEN=glc_not_a_real_access_policy_token
export GRAFANA_CONNECTIONS_API_URL=https://connections-api.example.grafana.net/ GRAFANA_STACK_ID=12345
export GRAFANA_CONNECTIONS_API_ACCESS_TOKEN="$FAKE_CONNECTIONS_TOKEN"
key=eyJhbGciOiJFUzI1NiJ9.not_a_real_temporal_key.c2lnbmF0dXJl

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

reset() {
  rm -f "$work"/store/*
  : >"$FAKE_CURL_LOG"
  : >"$FAKE_ARGV_LOG"
  unset FAKE_WRITE_FAIL
}

run() {
  out="$(printf '%s\n' "$1" | bash "$script" "${@:2}" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

stored() { jq -e "$@" "$FAKE_STORE/temporal-cloud" >/dev/null; }
never_printed() { ! grep -q -- "$1" <<<"$out$(cat "$work/stderr")"; }
job=https://connections-api.example.grafana.net/api/v1/stacks/12345/metrics-endpoint/jobs/temporal-cloud

# First run: the job is created with the scrape contract.
reset
run "$key"
expect 0 created "a new scrape job"
check "created once after one read" test "$(cut -d' ' -f1,2 "$FAKE_CURL_LOG")" = "GET $job
POST $job"
check "enabled, every minute (Temporal aggregates per minute; 60 scrapes an hour fit its 180)" stored '.enabled == true and .scrape_interval_seconds == 60'
# shellcheck disable=SC2016 # jq variables, not shell ones
check "the key is a bearer token, without its newline" stored --arg k "$key" '.authentication_method == "bearer" and .bearer_token == $k'
check "only Sereno's namespaces and the metrics the dashboards read" stored '.url == "https://metrics.temporal.io/v1/metrics?namespaces=sereno-*&metrics=temporal_cloud_v1_activity_fail_count&metrics=temporal_cloud_v1_activity_timeout_count&metrics=temporal_cloud_v1_approximate_backlog_age"'
check "no basic credentials and no extra labels" stored 'has("basic_username") or has("basic_password") or has("static_labels") | not'
check "the key is never printed" never_printed "$key"
check "the Grafana token is never printed" never_printed "$FAKE_CONNECTIONS_TOKEN"
not_in_log() { ! grep -q -e "$key" -e "$FAKE_CONNECTIONS_TOKEN" "$FAKE_CURL_LOG"; }
check "no secret reaches the requests' log" not_in_log
not_in_argv() { [ -s "$FAKE_ARGV_LOG" ] && ! grep -q -e "$key" -e "$FAKE_CONNECTIONS_TOKEN" "$FAKE_ARGV_LOG"; }
check "neither the Temporal key nor the Grafana token is in curl's argv" not_in_argv
check "every call has time limits" test "$(grep -vc ' 10/30$' "$FAKE_CURL_LOG")" -eq 0

# Second run: the same job is updated in place, so the script also rotates the key.
: >"$FAKE_CURL_LOG"
run "${key}_rotated"
expect 0 updated "an existing scrape job"
check "updated by name" test "$(cut -d' ' -f1,2 "$FAKE_CURL_LOG")" = "GET $job
PUT $job"
# shellcheck disable=SC2016 # jq variables, not shell ones
check "the new key is stored" stored --arg k "${key}_rotated" '.bearer_token == $k'

# Grafana refuses the write.
reset
FAKE_WRITE_FAIL=1 run "$key"
expect 1 "" "a refused write"
check "the refusal says why" grep -q 'created failed: HTTP 400 invalid url' "$work/stderr"

# A wrong Grafana token stops before any write.
reset
GRAFANA_CONNECTIONS_API_ACCESS_TOKEN=glc_wrong run "$key"
expect 1 "" "a rejected Grafana token"
check "a rejected token is reported" grep -q 'reading the scrape job failed: HTTP 401' "$work/stderr"
check "nothing written with a rejected token" test "$(grep -c -e '^POST' -e '^PUT' "$FAKE_CURL_LOG")" -eq 0

# Bad input never reaches Grafana.
reset
run ""
expect 2 "" "an empty key"
run "not a key; rm -rf /"
expect 2 "" "a value that is not an API key"
check "a malformed value is not echoed" never_printed "rm -rf"
run "$key" extra-argument
expect 2 "" "an argument"
GRAFANA_STACK_ID="" run "$key"
expect 2 "" "without GRAFANA_STACK_ID"
GRAFANA_STACK_ID="12/../34" run "$key"
expect 2 "" "a stack id that is not a number"
GRAFANA_CONNECTIONS_API_ACCESS_TOKEN="" run "$key"
expect 2 "" "without the access token"
check "Grafana is not called on bad input" test ! -s "$FAKE_CURL_LOG"

echo "$passed passed"
[ "$failed" -eq 0 ]

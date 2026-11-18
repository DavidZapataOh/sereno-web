#!/usr/bin/env bash
# Runs synthetic-check.sh against a fake `curl` that plays the Synthetic Monitoring API.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../synthetic-check.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin"
cat >"$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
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
[ "$(cat "$header")" = "Authorization: Bearer $FAKE_SM_TOKEN" ] || { respond 401 '{"msg":"unauthorized"}'; exit 0; }
api=https://sm.example.net/api/v1/check
case "$method $url" in
  "GET $api/query?job=api-readyz&target=https%3A%2F%2Fapi.staging.sereno.finance%2Fhealthz")
    if [ -f "$FAKE_CHECK" ]; then respond 200 "$(cat "$FAKE_CHECK")"; else respond 404 '{"msg":"check not found"}'; fi
    ;;
  "POST $api/update")
    if [ -n "${FAKE_UPDATE_FAIL:-}" ]; then
      respond 500 '{"msg":"internal"}'
      exit 0
    fi
    cp "$data" "$FAKE_CHECK"
    respond 200 "$(cat "$data")"
    ;;
  *) respond 404 '{"msg":"not found"}' ;;
esac
FAKE
chmod +x "$work/bin/curl"

export PATH="$work/bin:$PATH"
export FAKE_CURL_LOG="$work/curl.log" FAKE_CHECK="$work/check.json"
export FAKE_SM_TOKEN=sm_not_a_real_token
export GRAFANA_SM_URL=https://sm.example.net GRAFANA_SM_ACCESS_TOKEN="$FAKE_SM_TOKEN"
job=api-readyz
target=https://api.staging.sereno.finance/healthz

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

# reset [enabled]: a check as the API returns it, with fields the update must carry back unchanged.
reset() {
  rm -f "$FAKE_CHECK"
  [ $# -eq 0 ] || jq -n --argjson enabled "$1" --arg target "$target" '{id: 42, tenantId: 7, job: "api-readyz",
    target: $target, enabled: $enabled, frequency: 120000, probes: [11, 22],
    settings: {http: {method: "GET"}}}' >"$FAKE_CHECK"
  : >"$FAKE_CURL_LOG"
  unset FAKE_UPDATE_FAIL
}

run() {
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

check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

check_is() { jq -e "$1" "$FAKE_CHECK" >/dev/null; }
updates() { grep -c '^POST' "$FAKE_CURL_LOG"; }

# A session starts: the disabled check is switched on, and nothing else about it changes.
reset false
run enable "$job" "$target"
expect 0 enabled "enable a disabled check"
check "the check is enabled" check_is '.enabled == true'
check "the rest of the check is sent back unchanged" check_is '.id == 42 and .tenantId == 7 and .frequency == 120000 and .probes == [11, 22] and .settings.http.method == "GET"'
check "every call has time limits" test "$(grep -vc ' 10/30$' "$FAKE_CURL_LOG")" -eq 0
check "the token never reaches curl's argv" test "$(grep -c "$FAKE_SM_TOKEN" "$FAKE_CURL_LOG")" -eq 0

# Idempotent: a check already in the wanted state is left alone.
reset true
run enable "$job" "$target"
expect 0 "already enabled" "enable an enabled check"
check "no update when nothing changes" test "$(updates)" -eq 0

# A session ends: the check is switched off.
reset true
run disable "$job" "$target"
expect 0 disabled "disable an enabled check"
check "the check is disabled" check_is '.enabled == false'

reset false
run disable "$job" "$target"
expect 0 "already disabled" "disable a disabled check"

# Failures are reported, never hidden.
reset
run enable "$job" "$target"
expect 1 "" "a missing check"
check "a missing check is named" grep -q "no check api-readyz for $target" "$work/stderr"

reset false
FAKE_UPDATE_FAIL=1 run enable "$job" "$target"
expect 1 "" "a refused update"

reset false
GRAFANA_SM_ACCESS_TOKEN=wrong run enable "$job" "$target"
expect 1 "" "a rejected token"
check "nothing updated with a rejected token" test "$(updates)" -eq 0

# Bad input never reaches the API.
reset false
run toggle "$job" "$target"
expect 2 "" "an unknown action"
run enable "$job"
expect 2 "" "a missing target"
GRAFANA_SM_URL="" run enable "$job" "$target"
expect 2 "" "without GRAFANA_SM_URL"
check "the API is not called on bad input" test ! -s "$FAKE_CURL_LOG"
check "the token is never printed" test "$(grep -c "$FAKE_SM_TOKEN" "$work/stderr")" -eq 0

echo "$passed passed"
[ "$failed" -eq 0 ]

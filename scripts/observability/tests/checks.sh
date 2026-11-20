#!/usr/bin/env bash
# Runs the staging checks against a fake `curl` that plays Grafana, Tempo, Loki, Sentry and the
# endpoints under test, and a fake ssm-run.sh that records what would run on the host.
# shellcheck disable=SC2016 # expected script text is matched literally
set -uo pipefail
cd "$(dirname "$0")" || exit 1

dir="$PWD/.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin" "$work/responses"

# Answers from $work/responses/<key>, where <key> is the request's path (and TraceQL/LogQL query) with
# every character outside [A-Za-z0-9] as _; a missing file answers 404. Every request is logged.
cat >"$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
out="" url="" headers_out="" writeout="" args=()
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2" && shift 2 ;;
    -D) headers_out="$2" && shift 2 ;;
    -w) writeout="$2" && shift 2 ;;
    -H)
      [[ "$2" != @* ]] || header_file="${2#@}"
      [ "$2" != 'Accept: application/protobuf' ] || suffix=.pb
      shift 2
      ;;
    --data-urlencode) args+=("$2") && shift 2 ;;
    --connect-timeout | --max-time | -m | -X | --data-binary) shift 2 ;;
    -*) shift ;;
    *) url="$1" && shift ;;
  esac
done
path="${url#https://*/}"
[[ "$url" == https://* ]] || path="$url"
query=""
for a in "${args[@]}"; do case "$a" in q=* | query=*) query="${a#*=}" ;; esac; done
printf '%s %s\n' "$path" "$query" >>"$FAKE_LOG"
if [ -n "${header_file:-}" ] && grep -q "not-a-real" "$header_file" &&
  ! grep -qE "Bearer ($FAKE_TOKEN|$SENTRY_AUTH_TOKEN)$" "$header_file"; then
  echo "curl: (22) 401" >&2
  exit 22
fi
key="$(printf '%s' "${path%%\?*}" | tr -c 'A-Za-z0-9' '_')"
file=""
for candidate in ${suffix:+"$FAKE_RESPONSES/$key$suffix"} "$FAKE_RESPONSES/$key.$(printf '%s' "$query" | shasum | cut -c1-12)" "$FAKE_RESPONSES/$key"; do
  [ -f "$candidate" ] && { file="$candidate"; break; }
done
code=200
[ -n "$file" ] || code=404
[ -z "$headers_out" ] || { [ -f "$FAKE_RESPONSES/headers" ] && cp "$FAKE_RESPONSES/headers" "$headers_out" || : >"$headers_out"; }
if [ -n "$writeout" ]; then
  [ -z "$out" ] || [ -z "$file" ] || cp "$file" "$out"
  printf '%s' "${FAKE_CODE:-$code}"
  exit 0
fi
[ "$code" = 200 ] || { echo "curl: (22) The requested URL returned error: 404" >&2; exit 22; }
if [ -n "$out" ]; then cp "$file" "$out"; else cat "$file"; fi
FAKE
chmod +x "$work/bin/curl"

cat >"$work/bin/ssm-run" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$3" >>"$FAKE_SSM_LOG"
FAKE
chmod +x "$work/bin/ssm-run"

export PATH="$work/bin:$PATH" FAKE_LOG="$work/curl.log" FAKE_SSM_LOG="$work/ssm.log" FAKE_RESPONSES="$work/responses"
export SENTRY_AUTH_TOKEN=not-a-real-sentry-token SENTRY_ORG=sereno-kx FAKE_TOKEN=not-a-real-viewer-token GRAFANA_URL=https://grafana.example.net GRAFANA_READ_TOKEN=not-a-real-viewer-token
export SSM_RUN="$work/bin/ssm-run" STAGING_HOST_ID=i-0123456789abcdef0

passed=0 failed=0
ok() { passed=$((passed + 1)); echo "ok    $1"; }
ko() { failed=$((failed + 1)); echo "FAIL  $1"; head -5 <<<"${output:-}" | sed 's/^/      | /'; }
expect() { if [ "$2" = "$3" ]; then ok "$1"; else ko "$1 (expected [$3], got [$2])"; fi; }
reset() { rm -f "$work"/responses/* "$FAKE_LOG" "$FAKE_SSM_LOG"; touch "$FAKE_LOG" "$FAKE_SSM_LOG"; unset FAKE_CODE; }
key() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '_'; }
respond() { printf '%s' "$2" >"$work/responses/$(key "$1")"; }
respond_query() { printf '%s' "$3" >"$work/responses/$(key "$1").$(printf '%s' "$2" | shasum | cut -c1-12)"; }
run() { output="$("$@" 2>&1)"; code=$?; }

rules=api/prometheus/grafana/api/v1/rules
alerts=api/prometheus/grafana/api/v1/alerts
slo_list=api/plugins/grafana-slo-app/resources/v1/slo
tempo=api/datasources/proxy/uid/grafanacloud-traces
loki=api/datasources/proxy/uid/grafanacloud-logs
prom=api/datasources/proxy/uid/grafanacloud-prom

rule_doc() { printf '{"data":{"groups":[{"rules":[{"name":"%s","labels":%s}]}]}}' "$1" "$2"; }
alert_doc() { printf '{"data":{"alerts":[{"labels":%s,"state":"%s","activeAt":"%s"}]}}' "$1" "$2" "$3"; }
iso_in() { date -u -r $(($(date -u +%s) + $1)) +%Y-%m-%dT%H:%M:%S.123456789Z 2>/dev/null || date -u -d "@$(($(date -u +%s) + $1))" +%Y-%m-%dT%H:%M:%S.123456789Z; }

echo "# slo-drill.sh"
reset
run "$dir/slo-drill.sh"
expect "no argument is a usage error" "$code" 2
run "$dir/slo-drill.sh" made-up-slo
expect "an unknown name is a usage error" "$code" 2
STAGING_HOST_ID=nope run "$dir/slo-drill.sh" api-down
expect "a malformed host id is a usage error" "$code" 2

reset
respond "$rules" '{"data":{"groups":[]}}'
run "$dir/slo-drill.sh" unverified-figures
expect "a missing rule fails" "$code" 1
expect "a missing rule says so" "$output" "no alert rule for unverified-figures in staging"
expect "a missing rule never touches the host" "$(wc -l <"$FAKE_SSM_LOG" | tr -d ' ')" 0

reset
respond "$rules" "$(rule_doc unverified-figures '{"sereno_env":"prod","severity":"page"}')"
run "$dir/slo-drill.sh" unverified-figures
expect "prod's rule is not staging's" "$code" 1

reset
respond "$rules" "$(rule_doc unverified-figures '{"sereno_env":"staging","severity":"page"}')"
respond "$alerts" "$(alert_doc '{"alertname":"unverified-figures","sereno_env":"staging"}' Alerting "$(iso_in 5)")"
DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" unverified-figures
expect "a firing alert that started with the drill passes" "$code" 0
expect "it reports how long it took" "$(grep -c '^ok: unverified-figures fired after [0-9]*s$' <<<"$output")" 1
script="$(sed -n "s/^echo '\([A-Za-z0-9+/=]*\)' | base64 -d.*/\1/p" "$FAKE_SSM_LOG" | base64 -d)"
expect "the injector sends the counter to the local Collector" \
  "$(grep -c 'unverified_figure_sent' <<<"$script"),$(grep -c '127.0.0.1:4318/v1/' <<<"$script")" "1,1"
expect "the injector ends on its own" "$(grep -c 'RuntimeMaxSec=660' "$FAKE_SSM_LOG")" 1
expect "the drill is stopped afterwards, and the API left alone" \
  "$(tail -1 "$FAKE_SSM_LOG")" "systemctl stop sereno-slo-drill-unverified-figures.service 2>/dev/null"

reset
respond "$rules" "$(rule_doc unverified-figures '{"sereno_env":"staging","severity":"page"}')"
respond "$alerts" "$(alert_doc '{"alertname":"unverified-figures","sereno_env":"staging"}' Alerting "$(iso_in -3600)")"
DRILL_TIMEOUT=2 DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" unverified-figures
expect "an alert firing since before the drill does not count" "$code" 1

reset
respond "$rules" "$(rule_doc unverified-figures '{"sereno_env":"staging","severity":"page"}')"
respond "$alerts" "$(alert_doc '{"alertname":"unverified-figures","sereno_env":"staging"}' Pending "$(iso_in 5)")"
DRILL_TIMEOUT=2 DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" unverified-figures
expect "a pending alert is not firing" "$code" 1

reset
respond "$slo_list" '{"slos":[{"name":"statements-reconciled (staging)","uuid":"abc123"},{"name":"statements-reconciled (prod)","uuid":"zzz"}]}'
respond "$rules" "$(rule_doc x '{"grafana_slo_uuid":"abc123","sereno_env":"staging","severity":"page"}')"
respond "$alerts" "$(alert_doc '{"grafana_slo_uuid":"abc123","sereno_env":"staging","severity":"notify"}' Alerting "$(iso_in 5)")"
DRILL_TIMEOUT=2 DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" statements-reconciled
expect "a slow burn is not the fast burn the drill waits for" "$code" 1
respond "$alerts" "$(alert_doc '{"grafana_slo_uuid":"abc123","sereno_env":"staging","severity":"page"}' Alerting "$(iso_in 5)")"
DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" statements-reconciled
expect "the SLO's fast burn passes" "$code" 0
script="$(sed -n "s/^echo '\([A-Za-z0-9+/=]*\)' | base64 -d.*/\1/p" "$FAKE_SSM_LOG" | tail -1 | base64 -d)"
expect "reconciled stays at 0 while supported grows" \
  "$(grep -c 'counter statements_supported "$n"),$(counter statements_reconciled 0)' <<<"$script")" 1

reset
respond "$slo_list" '{"slos":[]}'
run "$dir/slo-drill.sh" web-availability
expect "an SLO that does not exist fails" "$code" 1

reset
respond "$rules" "$(rule_doc api-down '{"sereno_env":"staging","severity":"page"}')"
respond "$alerts" "$(alert_doc '{"alertname":"api-down","sereno_env":"staging"}' Alerting "$(iso_in 5)")"
DRILL_POLL_SECONDS=1 run "$dir/slo-drill.sh" api-down
script="$(sed -n "s/^echo '\([A-Za-z0-9+/=]*\)' | base64 -d.*/\1/p" "$FAKE_SSM_LOG" | base64 -d)"
expect "api-down stops the API and starts it again when it ends" \
  "$(grep -c '^systemctl stop sereno-api@8081.service$' <<<"$script"),$(grep -c "^trap 'systemctl start sereno-api@8081.service' EXIT$" <<<"$script")" "1,1"
expect "and starts the API when the drill ends early" \
  "$(tail -1 "$FAKE_SSM_LOG")" "systemctl stop sereno-slo-drill-api-down.service 2>/dev/null; systemctl start sereno-api@8081.service"

echo "# pii-audit.sh"
reset
respond "$tempo/api/search" '{"traces":[]}'
respond "$loki/loki/api/v1/query" '{"data":{"result":[]}}'
run "$dir/pii-audit.sh"
expect "nothing found passes" "$code" 0
expect "every forbidden key is searched in traces" \
  "$(grep -o 'span\.\"[^"]*\" != nil' "$FAKE_LOG" | sort -u | wc -l | tr -d ' ')" \
  "$(jq '.keys.forbidden | unique | length' "$dir/../../crates/telemetry/tests/fixtures/pii-canaries.json")"
expect "traces are scoped to staging" "$(grep "$tempo" "$FAKE_LOG" | grep -vc 'resource.deployment.environment.name = "staging"')" 0
expect "logs are searched for keys and canaries" "$(grep -c "$loki" "$FAKE_LOG")" 2
expect "logs are scoped to staging" "$(grep "$loki" "$FAKE_LOG" | grep -vc '{deployment_environment_name="staging"}')" 0
first_batch="$(grep "$tempo/api/search" "$FAKE_LOG" | head -1 | cut -d' ' -f2-)"
respond_query "$tempo/api/search" "$first_batch" '{"traces":[{"traceID":"x"}]}'
run "$dir/pii-audit.sh"
expect "a trace with a forbidden key fails" "$code" 1
expect "it names what it found" "$(grep -c '^FOUND: 1 traces with a forbidden key among: ' <<<"$output")" 1
rm "$work/responses/$(key "$tempo/api/search").$(printf '%s' "$first_batch" | shasum | cut -c1-12)"
respond "$loki/loki/api/v1/query" '{"data":{"result":[{"value":[0,"3"]}]}}'
run "$dir/pii-audit.sh"
expect "log lines with personal data fail" "$code" 1
run "$dir/pii-audit.sh" --seed
expect "--seed needs the OTLP endpoint" "$code" 2
run "$dir/pii-audit.sh" --nope
expect "an unknown option is a usage error" "$code" 2

echo "# trace-chain.sh"
reset
run "$dir/trace-chain.sh" web
expect "web without a page that calls the API is not checkable yet" "$code" 2
WHATSAPP_APP_SECRET=s FAKE_CODE=404 run "$dir/trace-chain.sh" whatsapp
expect "whatsapp without its webhook route is not checkable yet" "$code" 2
expect "it says the route is missing" "$output" "whatsapp: the API has no WhatsApp webhook route (HTTP 404); this entry's trace cannot be checked yet"
run "$dir/trace-chain.sh" sms
expect "an unknown entry is a usage error" "$code" 2

trace_doc() {
  printf '{"batches":['
  local first=true service name db
  while read -r service name db; do
    $first || printf ','
    first=false
    printf '{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"%s"}}]},"scopeSpans":[{"spans":[{"name":"%s","attributes":[%s]}]}]}' \
      "$service" "${name//_/ }" "$([ "$db" = - ] || printf '{"key":"db.system.name","value":{"stringValue":"%s"}}' "$db")"
  done
  printf ']}'
}
reset
respond webhooks/whatsapp 'ok'
printf 'HTTP/2 200\r\ntraceresponse: 00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01\r\n' >"$work/responses/headers"
respond "$tempo/api/traces/0af7651916cd43dd8448eb211c80319c" "$(trace_doc <<'SPANS'
api POST_/webhooks/whatsapp -
worker workflow_reply -
worker activity_answer -
api SELECT postgresql
SPANS
)"
API_URL=https://api.example.net WHATSAPP_APP_SECRET=s run "$dir/trace-chain.sh" whatsapp
expect "a whatsapp trace with every hop passes" "$code" 0
respond "$tempo/api/traces/0af7651916cd43dd8448eb211c80319c" "$(trace_doc <<'SPANS'
api POST_/webhooks/whatsapp -
worker workflow_reply -
api SELECT postgresql
SPANS
)"
API_URL=https://api.example.net WHATSAPP_APP_SECRET=s TRACE_WAIT_SECONDS=0 run "$dir/trace-chain.sh" whatsapp
expect "a trace without the worker's activity fails" "$code" 1
expect "it names the missing hop" "$(grep -c 'lacks: worker activity' <<<"$output")" 1
respond "$tempo/api/traces/0af7651916cd43dd8448eb211c80319c" "$(trace_doc <<'SPANS'
api POST_/webhooks/whatsapp -
worker workflow_reply -
worker activity_answer -
SPANS
)"
API_URL=https://api.example.net WHATSAPP_APP_SECRET=s TRACE_WAIT_SECONDS=0 run "$dir/trace-chain.sh" whatsapp
expect "a trace without PostgreSQL fails" "$code" 1

echo "# free-tier-fit.sh"
reset
export NOW=2000003600
since=2000000000
fit() {
  respond_query "$prom/api/v1/query" 'count({__name__=~".+"})' "{\"data\":{\"result\":[{\"value\":[0,\"$1\"]}]}}"
  respond_query "$prom/api/v1/query" 'count({deployment_environment_name="staging"})' "{\"data\":{\"result\":[{\"value\":[0,\"$2\"]}]}}"
  respond "$tempo/api/metrics/query_range" "{\"series\":[{\"samples\":[{\"timestampMs\":\"1\"},{\"value\":$(($3 - 20))},{\"value\":20}]}]}"
  respond "$tempo/api/search" '{"traces":[{"traceID":"t1"}]}'
  head -c "$4" /dev/zero >"$work/responses/$(key "$tempo/api/traces/t1").pb"
  respond "$tempo/api/traces/t1" '{"batches":[{"scopeSpans":[{"spans":[{"name":"a"},{"name":"b"}]}]}]}'
  respond "$loki/loki/api/v1/query" "{\"data\":{\"result\":[{\"value\":[0,\"$5\"]}]}}"
  respond "api/0/organizations/sereno-kx/stats_v2/" "{\"groups\":[{\"totals\":{\"sum(quantity)\":$6}}]}"
}
# 10 users for 1 hour: 720 spans in traces of 2 spans and 1,000 protobuf bytes, 0.1 MB of logs, no errors.
fit 2000 1000 720 1000 100000 0
run "$dir/free-tier-fit.sh" --since "$since" --users 10
expect "small volumes fit" "$code" 0
expect "series: the stack plus prod's copy" "$(grep -c '^active series: 3000 of 10000 series at 1,000 users = 30 %' <<<"$output")" 1
expect "traces: 720 spans x 500 B for 10 users, at prod's 10 %" "$(grep -c '^traces: 2.592 of 50 GB at 1,000 users = 5.2 %; 80 % at 15432 users$' <<<"$output")" 1
expect "logs scale per user and per month" "$(grep -c '^logs: 7.2 of 50 GB at 1,000 users = 14.4 %; 80 % at 5555 users$' <<<"$output")" 1
expect "synthetic executions are fixed" "$(grep -c '^synthetic executions: 45600 of 100000 executions at 1,000 users = 45.6 %; 80 % at any number' <<<"$output")" 1
fit 2000 1000 720 1000 100000 20
run "$dir/free-tier-fit.sh" --since "$since" --users 10
expect "errors over half the Sentry quota fail" "$code" 1
expect "it names the quota" "$(grep -c 'FAIL: Sentry errors over 50 %' <<<"$output")" 1
expect "and where it reaches 80 %" "$(grep -c '^Sentry errors: 1440000 of 5000 errors at 1,000 users = 28800 %; 80 % at 2 users$' <<<"$output")" 1
fit 2000 1000 720 1000 100000 0
run "$dir/free-tier-fit.sh" --since "$since" --users 0
expect "without users everything is the fixed floor" "$code" 0
expect "the floor's logs are one month of the session's" "$(grep -c '^logs: 0.072 of 50 GB at 1,000 users = 0.1 %; 80 % at any number' <<<"$output")" 1
expect "the floor's traces too, at prod's sampling" "$(grep -c '^traces: 0.026 of 50 GB at 1,000 users = 0.1 %' <<<"$output")" 1
fit 2000 1000 720 1000 100000 10
run "$dir/free-tier-fit.sh" --since "$since" --users 0
expect "errors on the floor count a month too" "$(grep -c '^Sentry errors: 7200 of 5000 errors at 1,000 users = 144 %' <<<"$output"),$code" "1,1"
run "$dir/free-tier-fit.sh" --since "$since"
expect "--users is required" "$code" 2
run "$dir/free-tier-fit.sh" --since $((NOW - 599)) --users 1
expect "a session under 10 minutes is refused" "$code" 2

echo
echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]

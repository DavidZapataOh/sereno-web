#!/usr/bin/env bash
# Projects what a staging session sent to Grafana Cloud and Sentry onto 1,000 users with prod's sampling,
# against the free plans: Grafana Cloud Free (10,000 active series, 50 GB of traces, 50 GB of logs, 100,000
# synthetic executions a month, https://grafana.com/pricing/) and Sentry Developer (5,000 errors a month,
# https://sentry.io/pricing/).
#   free-tier-fit.sh --since <epoch seconds> --users <n>
#     <n> is the number of active users the session's traffic stands for. Traces, logs and errors are
#     taken as proportional to users: measured over the session, divided by <n>, scaled to 30 days and
#     1,000 users, traces at prod's sampling (TRACE_SAMPLING, 0.10). With --users 0 the session had no
#     user traffic: what it sent is the fixed floor (health checks, probes, the host), scaled to 30 days. Active series do not grow with users
#     (every label is bounded): prod adds a copy of staging's series to what the stack holds now.
#     Synthetic executions are fixed by the checks: prod's probes all month and staging's within its
#     40-hour budget.
# Trace bytes are the session's span count (TraceQL metrics) times the mean protobuf size of a span in a
# sample of its traces. NOW (epoch seconds) replaces the current time. Needs GRAFANA_URL, GRAFANA_READ_TOKEN, SENTRY_AUTH_TOKEN and SENTRY_ORG.
# Prints each quota's use at 1,000 users and the users at which it reaches 80 %. Exits 0 when every quota
# stays at or under 50 %, 1 when one passes it, 2 on bad arguments or a failed read.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/observability/grafana.sh
. "$here/grafana.sh"

usage() { echo "usage: $(basename "$0") --since <epoch seconds> --users <n>" >&2; exit 2; }
since="" users=""
while [ $# -gt 0 ]; do
  case "$1" in
    --since) [ $# -ge 2 ] || usage; since="$2"; shift 2 ;;
    --users) [ $# -ge 2 ] || usage; users="$2"; shift 2 ;;
    *) usage ;;
  esac
done
[[ "$since" =~ ^[0-9]{10}$ ]] && [[ "$users" =~ ^(0|[1-9][0-9]*)$ ]] || usage
[ -n "${SENTRY_AUTH_TOKEN:-}" ] && [ -n "${SENTRY_ORG:-}" ] || { echo "SENTRY_AUTH_TOKEN and SENTRY_ORG are needed" >&2; exit 2; }
env_name="${FIT_ENV:-staging}"
sampling="${TRACE_SAMPLING:-0.10}"
grafana_init || exit 2
work="$(mktemp -d)"
trap 'rm -rf "$work"; grafana_cleanup' EXIT

now="${NOW:-$(date -u +%s)}"
window=$((now - since))
[ "$window" -ge 600 ] || { echo "the session must be at least 10 minutes old" >&2; exit 2; }

# Active series: the whole stack now, plus prod's copy of the environment's own series.
stack_series="$(promql_value "$PROM_UID" 'count({__name__=~".+"})')"
env_series="$(promql_value "$PROM_UID" "count({deployment_environment_name=\"$env_name\"})")"
[ -n "$stack_series" ] || { echo "no active series in the stack" >&2; exit 2; }

# Spans in the session, summed per minute (wider steps undercount), and the mean size of a span over a
# sample of its traces.
scope="{ resource.deployment.environment.name = \"$env_name\" }"
spans="$(grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/metrics/query_range" -G \
  --data-urlencode "q=$scope | count_over_time()" --data-urlencode "start=$since" --data-urlencode "end=$now" \
  --data-urlencode step=60s | jq '[.series[]?.samples[]? | .value // 0 | tonumber] | add // 0')"
grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/search" -G --data-urlencode "q=$scope" \
  --data-urlencode "start=$since" --data-urlencode "end=$now" --data-urlencode limit=20 |
  jq -r '.traces[]?.traceID' >"$work/sample"
sample_bytes=0 sample_spans=0
while read -r id; do
  bytes="$(grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/traces/$id" -H 'Accept: application/protobuf' | wc -c)"
  count="$(grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/traces/$id" -H 'Accept: application/json' |
    jq '[(.batches // .trace.resourceSpans // [])[] | (.scopeSpans // [])[] | .spans | length] | add // 0')"
  sample_bytes=$((sample_bytes + bytes)) sample_spans=$((sample_spans + count))
done <"$work/sample"

log_bytes="$(grafana_get "/api/datasources/proxy/uid/$LOKI_UID/loki/api/v1/query" -G \
  --data-urlencode "query=sum(bytes_over_time({deployment_environment_name=\"$env_name\"}[${window}s]))" |
  jq -r '.data.result[0].value[1] // "0"')"

(umask 077 && printf 'Authorization: Bearer %s\n' "$SENTRY_AUTH_TOKEN" >"$work/sentry")
errors="$(curl -fsS --connect-timeout 10 --max-time 60 -H @"$work/sentry" -G \
  "https://sentry.io/api/0/organizations/$SENTRY_ORG/stats_v2/" --data-urlencode 'field=sum(quantity)' \
  --data-urlencode category=error --data-urlencode outcome=accepted \
  --data-urlencode "start=$(date -u -r "$since" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d "@$since" +%Y-%m-%dT%H:%M:%SZ)" \
  --data-urlencode "end=$(date -u -r "$now" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d "@$now" +%Y-%m-%dT%H:%M:%SZ)" \
  --data-urlencode interval=1h | jq '[.groups[]?.totals["sum(quantity)"]] | add // 0')"

jq -n --argjson users "$users" --argjson window "$window" --argjson sampling "$sampling" \
  --argjson stack_series "$stack_series" --argjson env_series "${env_series:-0}" \
  --argjson spans "$spans" --argjson sample_bytes "$sample_bytes" --argjson sample_spans "$sample_spans" \
  --argjson log_bytes "$log_bytes" --argjson errors "$errors" '
  def month: 30 * 86400;
  def gb: 1000000000;
  # Monthly volume from what the session measured: per user, or all of it fixed without users.
  def monthly($v): $v * (month / $window);
  def per_user($v): if $users == 0 then 0 else monthly($v) / $users end;
  def fixed($v): if $users == 0 then monthly($v) else 0 end;
  (if $sample_spans > 0 then $sample_bytes / $sample_spans else 0 end) as $span_bytes
  | [
      {quota: "active series", limit: 10000, unit: "series", fixed: ($stack_series + $env_series), per_user: 0},
      {quota: "traces", limit: 50, unit: "GB", fixed: (fixed($spans * $span_bytes) * $sampling / gb),
       per_user: (per_user($spans * $span_bytes) * $sampling / gb)},
      {quota: "logs", limit: 50, unit: "GB", fixed: (fixed($log_bytes) / gb), per_user: (per_user($log_bytes) / gb)},
      # Two probes every 2 minutes: prod all month, staging at most 40 hours.
      {quota: "synthetic executions", limit: 100000, unit: "executions", fixed: (2 * 30 * 24 * 30 + 2 * 30 * 40), per_user: 0},
      {quota: "Sentry errors", limit: 5000, unit: "errors", fixed: fixed($errors), per_user: per_user($errors)}
    ]
  | map(. + {at_1000: (.fixed + 1000 * .per_user)} | . + {
      share: (.at_1000 / .limit),
      users_at_80: (if .per_user > 0 then ((0.8 * .limit - .fixed) / .per_user | floor) else null end)})
  | {measured: {window_seconds: $window, users: $users, spans: $spans, span_bytes: $span_bytes,
      log_bytes: $log_bytes, errors: $errors, stack_series: $stack_series, env_series: $env_series},
     quotas: .}' >"$work/fit.json"

jq -r '.measured | "measured over \(.window_seconds)s for \(.users) users: \(.spans) spans (\(.span_bytes | floor) B each), \(.log_bytes) B of logs, \(.errors) errors, \(.stack_series) series in the stack (\(.env_series) of them staging)"' "$work/fit.json"
jq -r '.quotas[] | "\(.quota): \(.at_1000 * 1000 | round / 1000) of \(.limit) \(.unit) at 1,000 users = \(.share * 1000 | round / 10) %; 80 % at \(if .users_at_80 == null then "any number of users (does not grow with users)" elif .users_at_80 < 0 then "0 users (already over)" else "\(.users_at_80) users" end)"' "$work/fit.json"
if jq -e '.quotas | all(.share <= 0.5)' "$work/fit.json" >/dev/null; then
  echo "ok: every quota at or under 50 % at 1,000 users"
else
  echo "FAIL: $(jq -r '[.quotas[] | select(.share > 0.5) | .quota] | join(", ")' "$work/fit.json") over 50 % at 1,000 users" >&2
  exit 1
fi

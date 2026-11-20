#!/usr/bin/env bash
# Breaks one SLO (or alert rule) in staging on purpose and waits for its alert to fire in Grafana.
#   slo-drill.sh <name>
#     api-availability, api-down       stop the API on the host (sereno-api@8081) so Caddy answers 502;
#                                      api-availability also sends requests through Caddy meanwhile.
#     web-availability                 server spans of service web ending in 500, as OTLP traces.
#     first-number-latency, whatsapp-reply-latency, statements-reconciled, deadline-alert-delivery,
#     unverified-figures               the SLI's own metrics, all bad events, as OTLP metrics.
# The events go to the host's Collector at 127.0.0.1:4318 with its bearer token, through Systems Manager,
# from a transient unit that ends on its own after DRILL_SECONDS (600) and restarts the API if it stopped it.
# An alert of <name> still pending or firing from before (an earlier run, or api-down during the
# api-availability outage) would hide the drill's own, so the drill first waits up to DRILL_RESOLVE_SECONDS
# (600) for it to resolve.
# Needs GRAFANA_URL, GRAFANA_READ_TOKEN, STAGING_HOST_ID and AWS credentials that can run commands on the host.
# Exits 0 when the alert fires within DRILL_TIMEOUT seconds of the first bad event, 1 when it does not, its
# rule does not exist or the earlier alert never resolves, 2 on bad arguments. DRILL_TIMEOUT is 300 for an
# alert rule and 420 for an SLO: Grafana SLO's burn alerts wait a fixed 2 minutes after its 1-minute
# recording rules, and web-availability also waits for the span metrics' 60 s flush.
# jq programs and the script the host runs are written in single quotes on purpose.
# shellcheck disable=SC2016
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/observability/grafana.sh
. "$here/grafana.sh"
ssm_run="${SSM_RUN:-$here/../../infra/scripts/ssm-run.sh}"

slos=(api-availability web-availability first-number-latency whatsapp-reply-latency statements-reconciled deadline-alert-delivery)
rules=(unverified-figures api-down)

usage() { echo "usage: $(basename "$0") <${slos[*]// /|}|${rules[*]// /|}>" >&2; exit 2; }
[ $# -eq 1 ] || usage
name="$1"
case " ${slos[*]} ${rules[*]} " in *" $name "*) ;; *) usage ;; esac
[[ "${STAGING_HOST_ID:-}" =~ ^i-[0-9a-f]{8,17}$ ]] || { echo "STAGING_HOST_ID must be the staging host's instance id" >&2; exit 2; }
duration="${DRILL_SECONDS:-600}" poll="${DRILL_POLL_SECONDS:-15}"
grafana_init || exit 2

injected=false
cleanup() {
  local code=$?
  if [ "$injected" = true ]; then
    local stop="systemctl stop sereno-slo-drill-$name.service 2>/dev/null"
    case "$name" in api-*) stop="$stop; systemctl start sereno-api@8081.service" ;; esac
    "$ssm_run" "$STAGING_HOST_ID" 120 "$stop" >/dev/null ||
      echo "warning: the drill may still run on the host (systemctl stop sereno-slo-drill-$name)" >&2
  fi
  grafana_cleanup
  exit "$code"
}
trap cleanup EXIT

# The rules and alert instances that belong to <name> in staging: an alert rule by its name (a rule's
# .name, an instance's alertname label), an SLO by its UUID.
matcher='.labels.sereno_env == "staging" and (.labels.alertname // .name) == $name'
uuid=""
if [[ " ${slos[*]} " == *" $name "* ]]; then
  uuid="$(grafana_get /api/plugins/grafana-slo-app/resources/v1/slo |
    jq -r --arg n "$name (staging)" '.slos[]? | select(.name == $n) | .uuid')"
  [ -n "$uuid" ] || { echo "no SLO named \"$name (staging)\"" >&2; exit 1; }
  matcher='.labels.sereno_env == "staging" and .labels.grafana_slo_uuid == $uuid and .labels.severity == "page"'
fi
rule_count="$(grafana_get /api/prometheus/grafana/api/v1/rules |
  jq --arg name "$name" --arg uuid "$uuid" "[.data.groups[]?.rules[]? | select($matcher)] | length")"
[ "$rule_count" -gt 0 ] || { echo "no alert rule for $name in staging" >&2; exit 1; }
timeout="${DRILL_TIMEOUT:-$([ -n "$uuid" ] && echo 420 || echo 360)}"

active_count() {
  alerts | jq --arg name "$name" --arg uuid "$uuid" "[.[] | select($matcher)
    | select(.state | ascii_downcase | test(\"^(alerting|firing|pending)\"))] | length"
}
resolve_deadline=$((SECONDS + ${DRILL_RESOLVE_SECONDS:-600}))
waited=false
while [ "$(active_count)" -gt 0 ]; do
  if [ "$SECONDS" -ge "$resolve_deadline" ]; then
    echo "FAIL: $name is still pending or firing from before; drill it once it resolves" >&2
    exit 1
  fi
  [ "$waited" = true ] || echo "$name: waiting for the alert left from before to resolve"
  waited=true
  sleep "$poll"
done

# The injector runs on the host as root. The API drills only stop the API; the others read the Collector's
# bearer token into a header file the script removes however it ends.
injector() {
  echo 'set -euo pipefail'
  case "$name" in
    api-availability | api-down)
      cat <<'API'
trap 'systemctl start sereno-api@8081.service' EXIT
systemctl stop sereno-api@8081.service
API
      ;;
    *)
      cat <<'OTLP'
header="$(mktemp)"
trap 'rm -f "$header"' EXIT
token="$(sed -n 's/^OTLP_BEARER_TOKEN=//p' /run/otelcol/env)"
printf 'Authorization: Bearer %s\n' "$token" >"$header"
resource() { printf '{"attributes":[{"key":"service.name","value":{"stringValue":"%s"}},{"key":"deployment.environment.name","value":{"stringValue":"staging"}}]}' "$1"; }
send() { curl -fsS -m 10 --retry 4 --retry-connrefused --retry-delay 2 -o /dev/null -H @"$header" -H 'Content-Type: application/json' --data-binary "$2" "http://127.0.0.1:4318/v1/$1"; }
counter() { printf '{"name":"%s","sum":{"aggregationTemporality":2,"isMonotonic":true,"dataPoints":[{"asInt":"%s","startTimeUnixNano":"%s","timeUnixNano":"%s"}]}}' "$1" "$2" "$start" "$now"; }
histogram() { printf '{"name":"%s","unit":"s","histogram":{"aggregationTemporality":2,"dataPoints":[{"count":"%s","sum":%s,"bucketCounts":%s,"explicitBounds":%s,"attributes":%s,"startTimeUnixNano":"%s","timeUnixNano":"%s"}]}}' "$1" "$2" "$3" "$4" "$5" "$6" "$start" "$now"; }
metrics() { send metrics "{\"resourceMetrics\":[{\"resource\":$(resource slo-drill),\"scopeMetrics\":[{\"scope\":{\"name\":\"slo-drill\"},\"metrics\":[$1]}]}]}"; }
hex() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }
OTLP
      ;;
  esac
  echo 'start="$(date +%s%N)" i=0'
  printf 'end=$((SECONDS + %d))\n' "$duration"
  echo 'while [ "$SECONDS" -lt "$end" ]; do'
  echo '  i=$((i + 1)) now="$(date +%s%N)" n=$((i * 10))'
  case "$name" in
    api-availability)
      echo '  for _ in 1 2 3 4 5 6 7 8 9 10; do curl -s -m 5 -o /dev/null --resolve "$API_DOMAIN:443:127.0.0.1" "https://$API_DOMAIN/healthz" || true; done'
      ;;
    api-down) echo '  :' ;;
    web-availability)
      cat <<'WEB'
  spans=""
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    spans="$spans${spans:+,}{\"traceId\":\"$(hex 16)\",\"spanId\":\"$(hex 8)\",\"name\":\"GET /slo-drill\",\"kind\":2,\"startTimeUnixNano\":\"$((now - 50000000))\",\"endTimeUnixNano\":\"$now\",\"attributes\":[{\"key\":\"http.route\",\"value\":{\"stringValue\":\"/slo-drill\"}},{\"key\":\"http.response.status_code\",\"value\":{\"intValue\":\"500\"}}],\"status\":{\"code\":2}}"
  done
  send traces "{\"resourceSpans\":[{\"resource\":$(resource web),\"scopeSpans\":[{\"scope\":{\"name\":\"slo-drill\"},\"spans\":[$spans]}]}]}"
WEB
      ;;
    first-number-latency)
      echo '  metrics "$(histogram first_number_latency "$n" $((n * 1000)) "[0,0,0,0,0,0,0,$n,0]" "[30,60,120,180,300,600,900,1800]" "[]")"'
      ;;
    whatsapp-reply-latency)
      echo '  metrics "$(histogram whatsapp_reply_latency "$n" $((n * 25)) "[0,0,0,0,0,0,0,0,$n,0]" "[0.5,1,2,3,5,8,12,20,30]" "[{\"key\":\"path\",\"value\":{\"stringValue\":\"deterministic\"}}]")"'
      ;;
    statements-reconciled) echo '  metrics "$(counter statements_supported "$n"),$(counter statements_reconciled 0)"' ;;
    deadline-alert-delivery) echo '  metrics "$(counter deadline_alert_due "$n"),$(counter deadline_alert_delivered_before_due 0)"' ;;
    unverified-figures) echo '  metrics "$(counter unverified_figure_sent "$n")"' ;;
  esac
  echo '  sleep 15'
  echo 'done'
}

script="$(injector | base64 | tr -d '\n')"
started="$(date -u +%s)"
injected=true
"$ssm_run" "$STAGING_HOST_ID" 120 "systemctl stop sereno-slo-drill-$name.service 2>/dev/null || true
echo '$script' | base64 -d >/run/sereno-slo-drill-$name.sh
systemd-run --quiet --unit=sereno-slo-drill-$name --collect -p RuntimeMaxSec=$((duration + 60)) \
  -p EnvironmentFile=/etc/caddy/env /bin/bash /run/sereno-slo-drill-$name.sh" >/dev/null
echo "$name: bad events flowing since $(date -u -r "$started" +%H:%M:%SZ 2>/dev/null || date -u -d "@$started" +%H:%M:%SZ)"

# Firing, and pending only since the drill began: an alert left over from an earlier run does not count.
while :; do
  firing="$(alerts | jq --arg name "$name" --arg uuid "$uuid" --argjson since "$started" "[.[] | select($matcher)
    | select(.state | ascii_downcase | test(\"^(alerting|firing)\"))
    | select((.activeAt | sub(\"\\\\.[0-9]+\"; \"\") | sub(\"[+]00:00$\"; \"Z\") | fromdateiso8601) >= \$since)] | length")"
  elapsed=$(($(date -u +%s) - started))
  if [ "$firing" -gt 0 ]; then
    echo "ok: $name fired after ${elapsed}s"
    exit 0
  fi
  if [ "$elapsed" -ge "$timeout" ]; then
    echo "FAIL: $name did not fire within ${timeout}s" >&2
    exit 1
  fi
  sleep "$poll"
done

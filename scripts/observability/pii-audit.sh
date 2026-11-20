#!/usr/bin/env bash
# Looks for personal data in what staging sent to Grafana Cloud over the last AUDIT_HOURS (24): every
# forbidden attribute key and every canary pattern of crates/telemetry/tests/fixtures/pii-canaries.json,
# in Tempo (TraceQL: span, resource, span-event and scope attributes, span names, status messages,
# exception events) and in Loki (LogQL: attributes and lines).
#   pii-audit.sh [--seed]
#     --seed first sends a span full of canaries through the public OTLP endpoint (OTEL_URL, with
#     OTLP_BEARER_TOKEN) and waits until it is searchable, so a clean result means the scrubbing worked
#     and not that nothing arrived.
# AUDIT_SINCE (epoch seconds) starts the window there instead. Needs GRAFANA_URL and GRAFANA_READ_TOKEN. Exits 0 when nothing is found, 1 when something is or the seed
# never arrives, 2 on bad arguments.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/observability/grafana.sh
. "$here/grafana.sh"
fixture="${PII_FIXTURE:-$here/../../crates/telemetry/tests/fixtures/pii-canaries.json}"
env_name="${AUDIT_ENV:-staging}"
hours="${AUDIT_HOURS:-24}"

seed=false
case "${1:-}" in
  "") ;;
  --seed) seed=true ;;
  *) echo "usage: $(basename "$0") [--seed]" >&2; exit 2 ;;
esac
[ $# -le 1 ] || { echo "usage: $(basename "$0") [--seed]" >&2; exit 2; }
[ -r "$fixture" ] || { echo "cannot read $fixture" >&2; exit 2; }
if [ "$seed" = true ]; then
  [[ "${OTEL_URL:-}" =~ ^https://[A-Za-z0-9.-]+$ ]] || { echo "OTEL_URL must be https://<host> for --seed" >&2; exit 2; }
  [ -n "${OTLP_BEARER_TOKEN:-}" ] || { echo "OTLP_BEARER_TOKEN is not set" >&2; exit 2; }
fi
grafana_init || exit 2
work="$(mktemp -d)"
trap 'rm -rf "$work"; grafana_cleanup' EXIT

end="$(date -u +%s)"
start="${AUDIT_SINCE:-$((end - hours * 3600))}"
[[ "$start" =~ ^[0-9]{10}$ ]] || { echo "AUDIT_SINCE must be epoch seconds" >&2; exit 2; }
found=0

if [ "$seed" = true ]; then
  audit_id="$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
  now="$(date -u +%s)000000000"
  # Every forbidden key holds a canary, and the name and status message carry the free-text ones.
  jq -n --slurpfile f "$fixture" --arg id "$audit_id" --arg env "$env_name" --arg now "$now" \
    --arg trace "$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')" --arg span "$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')" '
    ($f[0].canaries) as $c
    | {resourceSpans: [{
        resource: {attributes: [{key: "service.name", value: {stringValue: "pii-audit"}},
                                {key: "deployment.environment.name", value: {stringValue: $env}}]},
        scopeSpans: [{scope: {name: "pii-audit"}, spans: [{
          traceId: $trace, spanId: $span, kind: 2,
          name: ("GET /audit " + ($c | map(tostring) | join(" "))),
          startTimeUnixNano: $now, endTimeUnixNano: $now,
          status: {code: 2, message: ($c | map(tostring) | join(" "))},
          attributes: ([{key: "sereno.audit_id", value: {stringValue: $id}}]
            + ([$f[0].keys.forbidden | to_entries[] | {key: .value, value: {stringValue: ($c[.key % ($c | length)] | tostring)}}]))
        }]}]
      }]}' >"$work/seed.json"
  (umask 077 && printf 'Authorization: Bearer %s\n' "$OTLP_BEARER_TOKEN" >"$work/bearer")
  code="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 30 -H @"$work/bearer" \
    -H 'Content-Type: application/json' --data-binary @"$work/seed.json" "$OTEL_URL/v1/traces")"
  [ "$code" = 200 ] || { echo "FAIL: the seed span was refused (HTTP $code)" >&2; exit 1; }
  deadline=$((SECONDS + ${SEED_WAIT_SECONDS:-180}))
  until [ "$(traceql_count "{ span.sereno.audit_id = \"$audit_id\" }" "$start" "$(($(date -u +%s) + 60))")" -gt 0 ]; do
    [ "$SECONDS" -lt "$deadline" ] || { echo "FAIL: the seed span never became searchable" >&2; exit 1; }
    sleep 10
  done
  echo "seed span $audit_id is in Tempo"
  end=$(($(date -u +%s) + 60))
fi

check() {
  local what="$1" count="$2"
  if [ "$count" != 0 ]; then
    echo "FOUND: $count $what"
    found=$((found + 1))
  fi
}

# TraceQL quotes attribute names that are not plain identifiers. Loki stores OTLP attributes with every
# character outside [A-Za-z0-9_] as an underscore.
jq -r '.keys.forbidden[]' "$fixture" >"$work/keys"
scope="resource.deployment.environment.name = \"$env_name\""
while read -r -a batch; do
  [ ${#batch[@]} -gt 0 ] || continue
  conditions=""
  for key in "${batch[@]}"; do
    for where in span resource event instrumentation; do
      conditions="$conditions${conditions:+ || }$where.\"$key\" != nil"
    done
  done
  check "traces with a forbidden key among: ${batch[*]}" \
    "$(traceql_count "{ $scope && ($conditions) }" "$start" "$end")"
done < <(xargs -n 10 <"$work/keys")

patterns="$(jq -r '[.patterns.email, .patterns.wamid, .patterns.ipv4] + [.key_only_canaries[]] | map("(?:" + . + ")") | join("|")' "$fixture")"
# A Colombian mobile number on its own (3xx xxx xxxx, with or without separators or +57).
patterns="$patterns|(?:^|[^0-9A-Za-z])(?:[+]57[ -]?)?3[0-9]{2}[ -]?[0-9]{3}[ -]?[0-9]{4}(?:[^0-9A-Za-z]|$)"
regex=".*(?:$patterns).*"
traceql_regex="$(jq -rn --arg r "$regex" '$r | @json')"
for field in name statusMessage event.exception.message; do
  check "traces with a canary in $field" \
    "$(traceql_count "{ $scope && $field =~ $traceql_regex }" "$start" "$end")"
done

# The environment's streams: Loki indexes deployment.environment.name as deployment_environment_name.
selector="{deployment_environment_name=\"$env_name\"}"
filters="$(sed 's/[^A-Za-z0-9_]/_/g; s/.*/& != ""/' "$work/keys" | sort -u | paste -sd'|' - | sed 's/|/ or /g')"
range="$((end - start))s"
check "log lines with a forbidden attribute" "$(logql_count "$selector | $filters" "$range")"
check "log lines with a canary" "$(logql_count "$selector |~ $(jq -rn --arg r "$patterns" '$r | @json')" "$range")"

if [ "$found" -eq 0 ]; then
  echo "ok: no personal data in $env_name's traces and logs since $(date -u -r "$start" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d "@$start" +%Y-%m-%dT%H:%M:%SZ)"
else
  echo "FAIL: personal data found in $found checks" >&2
  exit 1
fi

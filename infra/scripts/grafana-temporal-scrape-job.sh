#!/usr/bin/env bash
# Creates or updates the Grafana Cloud Metrics Endpoint scrape job temporal-cloud, which reads Temporal Cloud's
# OpenMetrics endpoint into the stack's Prometheus. It lives outside Terraform because it holds a Temporal Cloud
# API key (service account with the Metrics Read-Only role), which must never reach the state; the provider
# keeps grafana_connections_metrics_endpoint_scrape_job's bearer token there.
# The API key is read from stdin. GRAFANA_CONNECTIONS_API_URL is the stack's Connections API URL,
# GRAFANA_STACK_ID its numeric id and GRAFANA_CONNECTIONS_API_ACCESS_TOKEN an access policy token with
# integration-management:read and :write and stacks:read. No secret reaches argv or the output.
# Prints "created" or "updated"; exits 1 when Grafana refuses, 2 on bad input.
# Usage: grafana-temporal-scrape-job.sh <temporal-metrics-api-key-file
set -euo pipefail

[ $# -eq 0 ] || { echo "usage: $(basename "$0") <temporal-metrics-api-key-file" >&2; exit 2; }
[ -n "${GRAFANA_CONNECTIONS_API_URL:-}" ] && [ -n "${GRAFANA_CONNECTIONS_API_ACCESS_TOKEN:-}" ] && [ -n "${GRAFANA_STACK_ID:-}" ] || {
  echo "GRAFANA_CONNECTIONS_API_URL, GRAFANA_CONNECTIONS_API_ACCESS_TOKEN and GRAFANA_STACK_ID are required" >&2
  exit 2
}
[[ "$GRAFANA_STACK_ID" =~ ^[0-9]+$ ]] || { echo "GRAFANA_STACK_ID is the stack's numeric id" >&2; exit 2; }

name=temporal-cloud
# The Connections API the Grafana provider calls for this resource:
# https://github.com/grafana/terraform-provider-grafana/blob/v4.53.0/internal/common/connectionsapi/client.go
api="${GRAFANA_CONNECTIONS_API_URL%/}/api/v1/stacks/$GRAFANA_STACK_ID/metrics-endpoint/jobs/$name"

# Only Sereno's namespaces and the metrics the Operations dashboard reads, so the scrape adds few series
# (https://docs.temporal.io/cloud/metrics/openmetrics/api-reference). Temporal aggregates per minute and
# allows 180 requests an hour per account, so the job scrapes once a minute.
url='https://metrics.temporal.io/v1/metrics?namespaces=sereno-*'
for metric in temporal_cloud_v1_activity_fail_count temporal_cloud_v1_activity_timeout_count temporal_cloud_v1_approximate_backlog_age; do
  url+="&metrics=$metric"
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
umask 077
printf 'Authorization: Bearer %s\n' "$GRAFANA_CONNECTIONS_API_ACCESS_TOKEN" >"$work/header"

if ! jq -Rse --arg url "$url" '
  rtrimstr("\n") as $key
  | if ($key | test("^[A-Za-z0-9._-]+$")) then . else error("not an API key") end
  | {
      enabled: true,
      authentication_method: "bearer",
      bearer_token: $key,
      url: $url,
      scrape_interval_seconds: 60
    }' >"$work/body.json" 2>/dev/null; then
  echo "stdin holds no Temporal Cloud API key" >&2
  exit 2
fi

# grafana <method> [body]: the HTTP status, 000 when no answer came within the limits; the response is left in
# $work/response.
grafana() {
  curl -sS --connect-timeout 10 --max-time 30 -X "$1" -o "$work/response" -w '%{http_code}' \
    -H @"$work/header" -H 'Content-Type: application/json' ${2:+--data-binary "@$2"} "$api" || true
}

status="$(grafana GET)"
case "$status" in
  200) status="$(grafana PUT "$work/body.json")" result=updated ;;
  404) status="$(grafana POST "$work/body.json")" result=created ;;
  *)
    echo "reading the scrape job failed: HTTP $status" >&2
    exit 1
    ;;
esac
if [[ "$status" != 2?? ]]; then
  echo "$result failed: HTTP $status $(jq -r '.message // empty' "$work/response" 2>/dev/null)" >&2
  exit 1
fi
echo "$result"

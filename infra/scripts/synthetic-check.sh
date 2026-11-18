#!/usr/bin/env bash
# Switches a Grafana Synthetic Monitoring check on or off, found by its job and target. Staging's API check
# exists disabled (infra/envs/observability) and runs only while a session is up, which keeps the probes
# within the free quota and api-down from firing on a staging that is down.
# GRAFANA_SM_URL is the Synthetic Monitoring API of the stack's region and GRAFANA_SM_ACCESS_TOKEN its access
# token, which never reaches argv.
# Prints "enabled", "disabled" or "already <state>"; exits 1 when the check is missing or the API refuses,
# 2 on bad input.
# Usage: synthetic-check.sh <enable|disable> <job> <target>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <enable|disable> <job> <target>" >&2; exit 2; }
[ $# -eq 3 ] || usage
case "$1" in
  enable) enabled=true ;;
  disable) enabled=false ;;
  *) usage ;;
esac
job="$2" target="$3"
[ -n "${GRAFANA_SM_URL:-}" ] && [ -n "${GRAFANA_SM_ACCESS_TOKEN:-}" ] || {
  echo "GRAFANA_SM_URL and GRAFANA_SM_ACCESS_TOKEN are required" >&2
  exit 2
}

# https://github.com/grafana/synthetic-monitoring-api-go-client (smapi.go: /check/query, /check/update)
api="${GRAFANA_SM_URL%/}/api/v1/check"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
umask 077
printf 'Authorization: Bearer %s\n' "$GRAFANA_SM_ACCESS_TOKEN" >"$work/header"

# sm <method> <url> [body]: the HTTP status, 000 when no answer came within the limits; the response is
# left in $work/response.
sm() {
  curl -sS --connect-timeout 10 --max-time 30 -X "$1" -o "$work/response" -w '%{http_code}' \
    -H @"$work/header" -H 'Content-Type: application/json' ${3:+--data-binary "@$3"} "$2" || true
}

query="job=$(jq -rn --arg v "$job" '$v | @uri')&target=$(jq -rn --arg v "$target" '$v | @uri')"
status="$(sm GET "$api/query?$query")"
case "$status" in
  200) ;;
  404) echo "no check $job for $target" >&2; exit 1 ;;
  *) echo "reading the check failed: HTTP $status" >&2; exit 1 ;;
esac

state="$([ "$enabled" = true ] && echo enabled || echo disabled)"
if jq -e --argjson enabled "$enabled" '.enabled == $enabled' "$work/response" >/dev/null; then
  echo "already $state"
  exit 0
fi

# The update takes the whole check, as the query returned it.
jq --argjson enabled "$enabled" '.enabled = $enabled' "$work/response" >"$work/check.json"
status="$(sm POST "$api/update" "$work/check.json")"
if [ "$status" != 200 ]; then
  echo "updating the check failed: HTTP $status" >&2
  exit 1
fi
echo "$state"

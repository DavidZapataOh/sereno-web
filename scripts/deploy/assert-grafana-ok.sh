#!/usr/bin/env bash
# The deploy gate before a release reaches the host: passes only when each named Grafana alert rule of the
# environment is Normal (jq/grafana-alerts-ok.jq, the filter the host's canary runs: no data passes; firing,
# pending, an evaluation error, a paused or missing rule fail). Grafana unreachable fails closed.
# Reads GRAFANA_URL (the stack), SERENO_ENV (the rules' sereno_env label) and GRAFANA_READ_TOKEN (alerting
# read), which reaches curl on stdin, never in argv.
# Exits 0 when the rules pass, 1 listing those that do not (or when Grafana cannot be read) and 2 on bad
# arguments or settings.
# Usage: assert-grafana-ok.sh <rule>...
set -euo pipefail

usage() { echo "usage: GRAFANA_URL=… SERENO_ENV=… GRAFANA_READ_TOKEN=… $(basename "$0") <rule>..." >&2; exit 2; }

[ $# -gt 0 ] || usage
[[ "${GRAFANA_URL:-}" =~ ^https://[A-Za-z0-9.-]+$ ]] || usage
[[ "${SERENO_ENV:-}" =~ ^(staging|prod)$ ]] || usage
# Goes into a curl config line; nothing that could end the quoted value.
[[ "${GRAFANA_READ_TOKEN:-}" =~ ^[A-Za-z0-9._~+/=-]{16,}$ ]] || usage

if ! rules_json="$(printf 'header = "Authorization: Bearer %s"\n' "$GRAFANA_READ_TOKEN" |
  curl -fsS --max-time 10 --retry 2 --retry-all-errors -K - "$GRAFANA_URL/api/prometheus/grafana/api/v1/rules")"; then
  echo "Grafana's rules could not be read" >&2
  exit 1
fi

rules="$(jq -nc '$ARGS.positional' --args "$@")"
jq -e --argjson rules "$rules" --arg env "$SERENO_ENV" -f "$(dirname "$0")/jq/grafana-alerts-ok.jq" <<<"$rules_json" >/dev/null || exit 1

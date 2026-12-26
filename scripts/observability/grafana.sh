# shellcheck shell=bash
# Sourced by the staging checks in this folder: read-only calls to the Grafana Cloud stack with a Viewer
# token, through Grafana's data source proxy (Mimir, Tempo, Loki) and its Prometheus-compatible alerting API.
# Needs GRAFANA_URL and GRAFANA_READ_TOKEN; the token goes through a 0600 header file, never argv.

PROM_UID="${PROM_UID:-grafanacloud-prom}"
TEMPO_UID="${TEMPO_UID:-grafanacloud-traces}"
LOKI_UID="${LOKI_UID:-grafanacloud-logs}"

grafana_init() {
  [[ "${GRAFANA_URL:-}" =~ ^https://[A-Za-z0-9.-]+$ ]] || { echo "GRAFANA_URL must be https://<host>" >&2; return 2; }
  [ -n "${GRAFANA_READ_TOKEN:-}" ] || { echo "GRAFANA_READ_TOKEN is not set" >&2; return 2; }
  grafana_work="$(mktemp -d)"
  (umask 077 && printf 'Authorization: Bearer %s\n' "$GRAFANA_READ_TOKEN" >"$grafana_work/auth")
}

grafana_cleanup() { [ -z "${grafana_work:-}" ] || rm -rf "$grafana_work"; }

# grafana_get <path> [curl options...]: the response body; fails on any HTTP error.
grafana_get() {
  local path="$1"
  shift
  curl -fsS --connect-timeout 10 --max-time 60 -H @"$grafana_work/auth" "$@" "$GRAFANA_URL$path"
}

# promql <data source uid> <query>: the instant query's result vector, as JSON.
promql() {
  grafana_get "/api/datasources/proxy/uid/$1/api/v1/query" -G --data-urlencode "query=$2" | jq -c '.data.result'
}

# promql_value <data source uid> <query>: the first sample's value, or empty when the vector is empty.
promql_value() {
  promql "$1" "$2" | jq -r '.[0].value[1] // empty'
}

# traceql_count <query> <start epoch> <end epoch>: how many traces match.
traceql_count() {
  grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/search" -G --data-urlencode "q=$1" \
    --data-urlencode "start=$2" --data-urlencode "end=$3" --data-urlencode limit=100 | jq '.traces // [] | length'
}

# logql_count <query> <range>: how many log lines match over the range ending now.
logql_count() {
  grafana_get "/api/datasources/proxy/uid/$LOKI_UID/loki/api/v1/query" -G \
    --data-urlencode "query=sum(count_over_time($1 [$2]))" | jq -r '.data.result[0].value[1] // "0"'
}

# alerts: every Grafana-managed alert instance (labels, state, activeAt).
alerts() {
  grafana_get /api/prometheus/grafana/api/v1/alerts | jq -c '.data.alerts // []'
}

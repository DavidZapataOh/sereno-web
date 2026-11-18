#!/usr/bin/env bash
# otelcol-secrets.service: reads the Collector's Grafana token and the bearer token the web sends
# from Secrets Manager into $RUNTIME_DIRECTORY/env (tmpfs, 0600, removed when the unit stops), which
# systemd loads as otelcol.service's environment. Values never reach argv, output or disk.
set -euo pipefail
umask 077

# Prints one field of a JSON secret, failing unless it is a single token-safe word.
field() {
  aws secretsmanager get-secret-value --secret-id "$1" --query SecretString --output text |
    python3 -c '
import json, re, sys
key = sys.argv[1]
value = json.load(sys.stdin).get(key)
if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9._~+/=-]{16,}", value):
    sys.exit(f"{key}: missing or not a token")
print(value)' "$2"
}

grafana="$(field "$GRAFANA_TOKENS_SECRET_ID" api_token)"
bearer="$(field "$TELEMETRY_KEYS_SECRET_ID" otlp_bearer_token)"
printf '%s=%s\n' GRAFANA_API_TOKEN "$grafana" OTLP_BEARER_TOKEN "$bearer" >"$RUNTIME_DIRECTORY/env.new"
mv "$RUNTIME_DIRECTORY/env.new" "$RUNTIME_DIRECTORY/env"

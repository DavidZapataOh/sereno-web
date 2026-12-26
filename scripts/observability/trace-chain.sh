#!/usr/bin/env bash
# Follows one request through staging and checks that its trace reaches every hop in Grafana Tempo.
#   trace-chain.sh web        GET the page of the Vercel preview that calls the API from the server
#                             (WEB_URL + WEB_TRACE_PATH); expects spans of web, api and PostgreSQL.
#   trace-chain.sh whatsapp   POST a webhook signed with X-Hub-Signature-256 (WHATSAPP_APP_SECRET) to the
#                             API's WhatsApp route (WHATSAPP_WEBHOOK_PATH, /webhooks/whatsapp by default);
#                             expects spans of api, the worker's workflow and activity, and PostgreSQL.
# The trace id comes from the API's traceresponse header or, failing that, from a TraceQL search for the
# entry's flow since the request. Needs GRAFANA_URL and GRAFANA_READ_TOKEN.
# Exits 0 when every hop is in the trace, 1 when one is missing or the trace never arrives, and 2 on bad
# arguments or when the entry's route does not exist yet.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/observability/grafana.sh
. "$here/grafana.sh"

usage() { echo "usage: $(basename "$0") <web|whatsapp>" >&2; exit 2; }
[ $# -eq 1 ] || usage
entry="$1"
api="${API_URL:-https://api.staging.sereno.finance}"
wait_seconds="${TRACE_WAIT_SECONDS:-120}"

not_yet() { echo "$entry: $1; this entry's trace cannot be checked yet" >&2; exit 2; }

case "$entry" in
  web)
    [ -n "${WEB_URL:-}" ] || not_yet "WEB_URL (the preview deployment) is not set"
    [ -n "${WEB_TRACE_PATH:-}" ] || not_yet "no page of the web calls the API from the server (WEB_TRACE_PATH)"
    flow_query='{ resource.service.name = "web" } >> { resource.service.name = "api" }'
    ;;
  whatsapp)
    [ -n "${WHATSAPP_APP_SECRET:-}" ] || not_yet "WHATSAPP_APP_SECRET is not set"
    export WHATSAPP_APP_SECRET
    flow_query='{ resource.service.name = "api" && span.sereno.flow = "whatsapp_reply" }'
    ;;
  *) usage ;;
esac
grafana_init || exit 2
work="$(mktemp -d)"
trap 'rm -rf "$work"; grafana_cleanup' EXIT

started="$(date -u +%s)"
case "$entry" in
  web)
    code="$(curl -sS -o /dev/null -D "$work/headers" -w '%{http_code}' --max-time 30 "$WEB_URL$WEB_TRACE_PATH")"
    [ "$code" != 404 ] || not_yet "$WEB_URL$WEB_TRACE_PATH answers 404"
    ;;
  whatsapp)
    # A text message as Meta's Cloud API delivers it; the sender is a test number, not a person.
    stamp="$(date -u +%s)"
    printf '{"object":"whatsapp_business_account","entry":[{"id":"0","changes":[{"field":"messages","value":{"messaging_product":"whatsapp","metadata":{"display_phone_number":"15550000000","phone_number_id":"0"},"messages":[{"from":"15550000000","id":"wamid.trace-chain-%s","timestamp":"%s","type":"text","text":{"body":"hola"}}]}}]}]}' \
      "$stamp" "$stamp" >"$work/body"
    # HMAC-SHA256 of the body with the app secret, read from the environment so it never reaches argv.
    signature="$(python3 -I -c 'import hashlib, hmac, os, sys
print(hmac.new(os.environb[b"WHATSAPP_APP_SECRET"], sys.stdin.buffer.read(), hashlib.sha256).hexdigest())' <"$work/body")"
    code="$(curl -sS -o /dev/null -D "$work/headers" -w '%{http_code}' --max-time 30 -X POST \
      -H 'Content-Type: application/json' -H "X-Hub-Signature-256: sha256=$signature" \
      --data-binary @"$work/body" "$api${WHATSAPP_WEBHOOK_PATH:-/webhooks/whatsapp}")"
    case "$code" in 404 | 405) not_yet "the API has no WhatsApp webhook route (HTTP $code)" ;; esac
    ;;
esac
[[ "$code" =~ ^2 ]] || { echo "FAIL: the $entry request answered HTTP $code" >&2; exit 1; }

# traceresponse: version-traceid-spanid-flags (W3C Trace Context Level 2).
trace_id="$(sed -n 's/^traceresponse: *[0-9a-f]\{2\}-\([0-9a-f]\{32\}\)-.*/\1/Ip' "$work/headers" | head -1)"
deadline=$((started + wait_seconds))
while :; do
  if [ -z "$trace_id" ]; then
    trace_id="$(grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/search" -G --data-urlencode "q=$flow_query" \
      --data-urlencode "start=$started" --data-urlencode "end=$(($(date -u +%s) + 60))" --data-urlencode limit=1 |
      jq -r '.traces[0].traceID // empty')"
  fi
  if [ -n "$trace_id" ] && grafana_get "/api/datasources/proxy/uid/$TEMPO_UID/api/traces/$trace_id" \
    -H 'Accept: application/json' >"$work/trace.json" 2>/dev/null; then
    # Each span with its service, for the checks below.
    jq -c '(.batches // .trace.resourceSpans // .resourceSpans // [])[]
      | ((.resource.attributes // []) | map(select(.key == "service.name"))[0].value.stringValue) as $service
      | (.scopeSpans // .instrumentationLibrarySpans // [])[].spans[]
      | {service: $service, name, db: ((.attributes // []) | map(select(.key == "db.system.name"))[0].value.stringValue)}' \
      "$work/trace.json" >"$work/spans"
    missing=()
    has() { jq -se "any(.[]; $1)" "$work/spans" >/dev/null || missing+=("$2"); }
    case "$entry" in
      web)
        has '.service == "web"' web
        has '.service == "api"' api
        ;;
      whatsapp)
        has '.service == "api"' api
        has '.service == "worker" and (.name | startswith("workflow "))' "worker workflow"
        has '.service == "worker" and (.name | startswith("activity "))' "worker activity"
        ;;
    esac
    has '.db == "postgresql"' "PostgreSQL (db.system.name)"
    if [ ${#missing[@]} -eq 0 ]; then
      echo "ok: trace $trace_id has $(jq -sr 'map(.service) | unique | join(", ")' "$work/spans") and PostgreSQL"
      exit 0
    fi
  fi
  if [ "$(date -u +%s)" -ge "$deadline" ]; then
    if [ -z "$trace_id" ]; then
      echo "FAIL: no trace of the $entry flow arrived within ${wait_seconds}s" >&2
    else
      echo "FAIL: trace $trace_id lacks: ${missing[*]:-every span}" >&2
    fi
    exit 1
  fi
  sleep 10
done

#!/usr/bin/env bash
# Creates or updates the Grafana contact point github-web-rollback, which sends the repository_dispatch
# event web-slo-fast-burn to sereno-web. It lives outside Terraform because it holds a GitHub token
# (fine-grained, Contents: write on sereno-web only), which must never reach the state; the notification
# policy in infra/envs/observability refers to it by name, so run this before that root's first apply.
# The GitHub token is read from stdin; GRAFANA_URL is the stack's URL and GRAFANA_AUTH a service account
# token that may write contact points. No token reaches argv or the output.
# Prints "created" or "updated"; exits 1 when Grafana refuses, 2 on bad input.
# Usage: grafana-rollback-contact-point.sh <github-token-file
set -euo pipefail

[ $# -eq 0 ] || { echo "usage: $(basename "$0") <github-token-file" >&2; exit 2; }
[ -n "${GRAFANA_URL:-}" ] && [ -n "${GRAFANA_AUTH:-}" ] || { echo "GRAFANA_URL and GRAFANA_AUTH are required" >&2; exit 2; }

uid=github-web-rollback
# https://grafana.com/docs/grafana/latest/developers/http_api/alerting_provisioning/#contact-points
api="${GRAFANA_URL%/}/api/v1/provisioning/contact-points"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
umask 077
printf 'Authorization: Bearer %s\n' "$GRAFANA_AUTH" >"$work/header"

# https://docs.github.com/en/rest/repos/repos#create-a-repository-dispatch-event. Resolved alerts send
# nothing: a resolve must not ask for another rollback. The payload carries the alert's name, when its first
# firing alert started (fired_at, RFC 3339) and that alert's rule (url), built with Grafana's JSON template
# functions (https://grafana.com/docs/grafana/latest/alerting/configure-notifications/manage-contact-points/integrations/webhook-notifier/).
if ! jq -Rse --arg uid "$uid" '
  rtrimstr("\n") as $token
  | if ($token | test("^[A-Za-z0-9_]+$")) then . else error("not a GitHub token") end
  | {
      uid: $uid,
      name: $uid,
      type: "webhook",
      disableResolveMessage: true,
      settings: {
        url: "https://api.github.com/repos/DavidZapataOh/sereno-web/dispatches",
        httpMethod: "POST",
        authorization_scheme: "Bearer",
        authorization_credentials: $token,
        headers: { Accept: "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28" },
        payload: { template: "{{ coll.Dict \"event_type\" \"web-slo-fast-burn\" \"client_payload\" (coll.Dict \"alert\" .CommonLabels.alertname \"fired_at\" (index .Alerts.Firing 0).StartsAt \"url\" (index .Alerts.Firing 0).GeneratorURL) | data.ToJSON }}" }
      }
    }' >"$work/body.json" 2>/dev/null; then
  echo "stdin holds no GitHub token" >&2
  exit 2
fi

# grafana <method> <url> [body]: the HTTP status, 000 when no answer came within the limits; the response
# is left in $work/response.
grafana() {
  curl -sS --connect-timeout 10 --max-time 30 -X "$1" -o "$work/response" -w '%{http_code}' \
    -H @"$work/header" -H 'Content-Type: application/json' ${3:+--data-binary "@$3"} "$2" || true
}

status="$(grafana GET "$api?name=$uid")"
if [ "$status" != 200 ]; then
  echo "listing contact points failed: HTTP $status" >&2
  exit 1
fi

if jq -e --arg uid "$uid" 'any(.[]; .uid == $uid)' "$work/response" >/dev/null; then
  status="$(grafana PUT "$api/$uid" "$work/body.json")" result=updated
else
  status="$(grafana POST "$api" "$work/body.json")" result=created
fi
if [[ "$status" != 2?? ]]; then
  echo "$result failed: HTTP $status $(jq -r '.message // empty' "$work/response" 2>/dev/null)" >&2
  exit 1
fi
echo "$result"

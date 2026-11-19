#!/usr/bin/env bash
# Rolls the web's production back with Vercel's Instant Rollback when its availability SLO burns fast and the
# deployment it serves went live inside the burn window (jq/web-rollback.jq decides; it is idempotent, as the
# alert repeats while it fires). In prod mode Grafana must first show a rule labelled rollback=web firing in
# prod: a dispatch alone never changes production. drill rolls back another project, without Grafana, and
# refuses the production one.
# Vercel's REST API (https://vercel.com/docs/instant-rollback): the project with rollbackInfo and its rollback
# candidates, POST /v1/projects/{id}/rollback/{deploymentId}, then the project's lastAliasRequest until its job
# is final, as `vercel rollback status` reads it, for at most 3 minutes (when Vercel treats it as stale).
# Reads VERCEL_TOKEN, VERCEL_TEAM_ID, VERCEL_PROJECT_ID (production's project) and FIRED_AT (the alert's start,
# RFC 3339, may be empty); prod also GRAFANA_URL and GRAFANA_READ_TOKEN (alerting read). Tokens reach curl in a
# private config file, never in argv.
# Prints one JSON object: status (ROLLED_BACK, NOT_ROLLED_BACK or FAILED), reason, project, from and to
# ({id, url}, when known), finished_at and seconds_since_fired (null when FIRED_AT is unknown). Exits 0 unless
# FAILED (1); 2 on bad arguments or settings.
# Usage: rollback-web.sh prod|drill <project id or name>
set -euo pipefail

usage() { echo "usage: VERCEL_TOKEN=… VERCEL_TEAM_ID=… VERCEL_PROJECT_ID=… $(basename "$0") prod|drill <project>" >&2; exit 2; }

[ $# -eq 2 ] && [[ "$1" =~ ^(prod|drill)$ ]] && [[ "$2" =~ ^[A-Za-z0-9_.-]+$ ]] || usage
mode="$1" project="$2"
[[ "${VERCEL_TOKEN:-}" =~ ^[A-Za-z0-9_-]{16,}$ ]] && [[ "${VERCEL_TEAM_ID:-}" =~ ^team_[A-Za-z0-9]+$ ]] &&
  [[ "${VERCEL_PROJECT_ID:-}" =~ ^prj_[A-Za-z0-9]+$ ]] || usage
if [ "$mode" = prod ]; then
  [[ "${GRAFANA_URL:-}" =~ ^https://[A-Za-z0-9.-]+$ ]] && [[ "${GRAFANA_READ_TOKEN:-}" =~ ^[A-Za-z0-9._~+/=-]{16,}$ ]] || usage
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
umask 077
printf 'header = "Authorization: Bearer %s"\n' "$VERCEL_TOKEN" >"$work/vercel"
api=https://api.vercel.com

# call <config> <method> <url> [json body]: the HTTP status (000 when no answer came in time); the response is
# left in $work/response.
call() {
  curl -sS --max-time 15 -K "$work/$1" -X "$2" -o "$work/response" -w '%{http_code}' \
    ${4:+-H 'Content-Type: application/json' --data-binary "$4"} "$3" 2>/dev/null || true
}

# Grafana writes StartsAt in RFC 3339 with fractional seconds; anything else is an unknown start.
fired="$(jq -n --arg t "${FIRED_AT:-}" '($t
  | capture("^(?<s>[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2})(\\.[0-9]+)?(?<z>Z|[+-][0-9]{2}:[0-9]{2})$")
  | (.s + "Z" | fromdateiso8601) - (if .z == "Z" then 0 else (.z[0:1] + "1" | tonumber) * ((.z[1:3] | tonumber) * 3600 + (.z[4:6] | tonumber) * 60) end))
  // null')"
from=null to=null project_id=null
# finish <status> <reason>: prints the result and exits.
finish() {
  jq -n --arg status "$1" --arg reason "$2" --argjson project "$project_id" --argjson from "$from" --argjson to "$to" \
    --argjson fired "$fired" '(now | floor) as $now | {status: $status, reason: $reason, project: $project, from: $from,
      to: $to, finished_at: ($now | todate), seconds_since_fired: (if $fired then $now - $fired else null end)}'
  [ "$1" != FAILED ] || exit 1
  exit 0
}
error_of() { jq -r '.error.message // .error.code // empty' "$work/response" 2>/dev/null || true; }

if [ "$mode" = prod ]; then
  printf 'header = "Authorization: Bearer %s"\n' "$GRAFANA_READ_TOKEN" >"$work/grafana"
  status="$(call grafana GET "$GRAFANA_URL/api/prometheus/grafana/api/v1/rules")"
  [ "$status" = 200 ] || finish NOT_ROLLED_BACK "Grafana's rules could not be read (HTTP $status), so the burn is unconfirmed"
  jq -e '.status == "success" and any(.data.groups[].rules[];
      .labels.rollback == "web" and .labels.sereno_env == "prod" and ((.state // "") | ascii_downcase) == "firing")' \
    "$work/response" >/dev/null ||
    finish NOT_ROLLED_BACK "the web's fast burn is not firing in prod in Grafana (no rule labelled rollback=web is)"
fi

status="$(call vercel GET "$api/v9/projects/$project?rollbackInfo=true&teamId=$VERCEL_TEAM_ID")"
[ "$status" = 200 ] || finish FAILED "Vercel's project $project could not be read: HTTP $status $(error_of)"
cp "$work/response" "$work/project.json"
id="$(jq -r '.id' "$work/project.json")"
[[ "$id" =~ ^prj_[A-Za-z0-9]+$ ]] || finish FAILED "Vercel's project $project has no project id"
project_id="\"$id\""
if [ "$mode" = drill ] && [ "$id" = "$VERCEL_PROJECT_ID" ]; then
  echo "a drill never rolls back production's project" >&2
  exit 2
fi

status="$(call vercel GET "$api/v7/deployments?projectId=$id&target=production&state=READY&rollbackCandidate=true&limit=20&teamId=$VERCEL_TEAM_ID")"
[ "$status" = 200 ] || finish FAILED "Vercel's production deployments could not be read: HTTP $status $(error_of)"
cp "$work/response" "$work/deployments.json"

decision="$(jq -n --argjson now "$(date +%s)" --argjson fired "$fired" -f "$(dirname "$0")/jq/web-rollback.jq" \
  "$work/project.json" "$work/deployments.json")"
from="$(jq -c '.from // null' <<<"$decision")" to="$(jq -c '.to // null' <<<"$decision")"
reason="$(jq -r '.reason' <<<"$decision")"
case "$(jq -r '.action' <<<"$decision")" in
  none) finish NOT_ROLLED_BACK "$reason" ;;
  fail) finish FAILED "$reason" ;;
esac

target="$(jq -r '.id' <<<"$to")"
[[ "$target" =~ ^dpl_[A-Za-z0-9]+$ ]] || finish FAILED "Vercel's deployment $target has no deployment id"
requested=$(($(date +%s) * 1000))
description="$(jq -rn --arg r "web availability SLO fast burn: $reason" '$r | @uri')"
status="$(call vercel POST "$api/v1/projects/$id/rollback/$target?teamId=$VERCEL_TEAM_ID&description=$description" '{}')"
[[ "$status" == 2?? ]] || finish FAILED "Vercel refused the rollback to $target: HTTP $status $(error_of)"

deadline=$(($(date +%s) + 180))
while :; do
  status="$(call vercel GET "$api/v9/projects/$id?rollbackInfo=true&teamId=$VERCEL_TEAM_ID")"
  job=""
  # Allows a minute of clock skew between the runner and Vercel.
  [ "$status" != 200 ] || job="$(jq -r --arg to "$target" --argjson since "$((requested - 60000))" '.lastAliasRequest
    | select(. != null and .type == "rollback" and .toDeploymentId == $to and .requestedAt >= $since) | .jobStatus' "$work/response")"
  case "$job" in
    succeeded) finish ROLLED_BACK "$reason" ;;
    failed | skipped) finish FAILED "Vercel's rollback to $target ended $job" ;;
  esac
  [ "$(date +%s)" -lt "$deadline" ] || finish FAILED "Vercel's rollback to $target did not finish within 3 minutes"
  sleep 2
done

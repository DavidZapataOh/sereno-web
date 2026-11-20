# A fake `curl`, first on PATH, that plays Vercel's REST API for one team and Grafana's rules API. The project
# (prj_sereno, named sereno) is $FAKE_VERCEL/project.json as GET /v9/projects/{idOrName}?rollbackInfo=true
# returns it; its READY production rollback candidates are $FAKE_VERCEL/deployments.json (GET /v7/deployments);
# a deployment by id is $FAKE_VERCEL/deployment-<id>.json (GET /v13/deployments/{id}). A rollback (POST
# /v1/projects/{id}/rollback/{deploymentId}) answers $FAKE_ROLLBACK_HTTP (201) and, when it succeeds, records the
# request in lastAliasRequest with job status $FAKE_JOB_STATUS (succeeded). Grafana's rules are $FAKE_RULES;
# FAKE_GRAFANA_DOWN answers 503. A request without the right bearer token gets 403. Each request is logged to
# $CALLS as "<method> <url>" and its argv to $CURL_ARGV.

fake_vercel() {
  fakes="$BATS_TEST_TMPDIR/bin"
  export CALLS="$BATS_TEST_TMPDIR/calls" CURL_ARGV="$BATS_TEST_TMPDIR/curl-argv" FAKE_VERCEL="$BATS_TEST_TMPDIR/vercel"
  export FAKE_VERCEL_TOKEN=vercel_not_a_real_token_0123456789 FAKE_GRAFANA_TOKEN=glsa_not_a_real_token_0123456789
  export VERCEL_TOKEN="$FAKE_VERCEL_TOKEN" VERCEL_TEAM_ID=team_sereno VERCEL_PROJECT_ID=prj_sereno
  export GRAFANA_URL=https://example.grafana.net GRAFANA_READ_TOKEN="$FAKE_GRAFANA_TOKEN"
  export FAKE_RULES="$BATS_TEST_DIRNAME/fixtures/rules-web-burn-firing.json"
  mkdir -p "$fakes" "$FAKE_VERCEL"
  : >"$CALLS" && : >"$CURL_ARGV"
  PATH="$fakes:$PATH"

  cat >"$fakes/curl" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$CURL_ARGV"
method=GET out=/dev/stdout format="" config="" url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method="$2" && shift 2 ;;
    -o) out="$2" && shift 2 ;;
    -w) format="$2" && shift 2 ;;
    -K) config="$2" && shift 2 ;;
    -H | --data-binary | --max-time | --connect-timeout | --retry) shift 2 ;;
    -*) shift ;;
    *) url="$1" && shift ;;
  esac
done
printf '%s %s\n' "$method" "$url" >>"$CALLS"
respond() {
  if [ -f "$2" ]; then cat "$2" >"$out"; else printf '%s' "$2" >"$out"; fi
  [ -z "$format" ] || printf '%s' "$1"
  [ -n "$format" ] || [[ "$1" == 2?? ]]
}
authorized() { [ "$(cat "$config")" = "header = \"Authorization: Bearer $1\"" ]; }
api=https://api.vercel.com
case "$url" in
  https://example.grafana.net/*)
    authorized "$FAKE_GRAFANA_TOKEN" || { respond 403 '{"message":"forbidden"}'; exit 22; }
    [ -z "${FAKE_GRAFANA_DOWN:-}" ] || { respond 503 'unavailable'; exit 22; }
    [ "$url" = https://example.grafana.net/api/prometheus/grafana/api/v1/rules ] || { respond 404 '{}'; exit 22; }
    respond 200 "$FAKE_RULES"
    exit 0 ;;
  "$api"/*) authorized "$FAKE_VERCEL_TOKEN" || { respond 403 '{"error":{"code":"forbidden"}}'; exit; } ;;
  *) echo "fake curl: unexpected URL $url" >&2; exit 6 ;;
esac
case "$method $url" in
  "GET $api/v9/projects/prj_sereno?rollbackInfo=true&teamId=team_sereno" | "GET $api/v9/projects/sereno?rollbackInfo=true&teamId=team_sereno" \
    | "GET $api/v9/projects/prj_drill?rollbackInfo=true&teamId=team_sereno")
    respond 200 "$FAKE_VERCEL/project.json" ;;
  "GET $api/v7/deployments?projectId=prj_"*"&target=production&state=READY&rollbackCandidate=true&limit=20&teamId=team_sereno")
    respond 200 "$FAKE_VERCEL/deployments.json" ;;
  "GET $api/v13/deployments/"*)
    id="${url#"$api/v13/deployments/"}" && id="${id%%\?*}"
    if [ -f "$FAKE_VERCEL/deployment-$id.json" ]; then respond 200 "$FAKE_VERCEL/deployment-$id.json"
    else respond 404 '{"error":{"code":"not_found"}}'; fi ;;
  "POST $api/v1/projects/"*/rollback/*)
    target="${url##*/rollback/}" && target="${target%%\?*}"
    http="${FAKE_ROLLBACK_HTTP:-201}"
    if [[ "$http" == 2?? ]]; then
      jq --arg to "$target" --arg job "${FAKE_JOB_STATUS:-succeeded}" --argjson at "$(($(date +%s) * 1000))" \
        '.lastAliasRequest = {type: "rollback", fromDeploymentId: .targets.production.id, toDeploymentId: $to, jobStatus: $job, requestedAt: $at}' \
        "$FAKE_VERCEL/project.json" >"$FAKE_VERCEL/project.next" && mv "$FAKE_VERCEL/project.next" "$FAKE_VERCEL/project.json"
      respond "$http" '{}'
    else
      respond "$http" '{"error":{"code":"conflict","message":"A rollback is already in progress"}}'
    fi ;;
  *) respond 404 '{"error":{"code":"not_found"}}' ;;
esac
FAKE
  chmod +x "$fakes/curl"
}

# vercel_project <production deployment> <seconds since it went live> [lastAliasRequest] [seconds since it was
# created]: project.json, with the production deployment aliased that long ago (and created a minute before,
# unless said).
vercel_project() {
  local now_ms=$(($(date +%s) * 1000))
  jq -n --arg id "$1" --argjson at "$((now_ms - $2 * 1000))" --argjson last "${3:-null}" \
    --argjson created "$((now_ms - ${4:-$(($2 + 60))} * 1000))" '{
    id: "prj_sereno", name: "sereno", accountId: "team_sereno",
    targets: {production: {id: $id, url: "sereno-\($id).vercel.app", createdAt: $created, readyAt: ($created + 55000), aliasAssigned: $at}},
    lastAliasRequest: $last
  }' >"$FAKE_VERCEL/project.json"
}

# vercel_candidates <deployment>:<seconds since it was created>...: deployments.json, newest first.
vercel_candidates() {
  local now_ms=$(($(date +%s) * 1000)) pair
  for pair in "$@"; do
    jq -n --arg id "${pair%%:*}" --argjson at "$((now_ms - ${pair##*:} * 1000))" \
      '{uid: $id, url: "sereno-\($id).vercel.app", created: $at, createdAt: $at, readyState: "READY", target: "production", isRollbackCandidate: true}'
  done | jq -s '{deployments: sort_by(-.created), pagination: {count: length, next: null, prev: null}}' >"$FAKE_VERCEL/deployments.json"
}

# grafana_burn <seconds since the burn started>: Grafana's rules with the web's fast burn firing, its alert active
# since then ("" for an alert without activeAt).
grafana_burn() {
  local active=null
  [ -z "$1" ] || active="\"$(ago "$1")\""
  jq --argjson active "$active" '.data.groups[0].rules[0].alerts = [{labels: {alertname: "SLO Fast Burn: web-availability (prod)"},
      state: "Alerting", value: "1e+00"} + (if $active then {activeAt: $active} else {} end)]' \
    "$BATS_TEST_DIRNAME/fixtures/rules-web-burn-firing.json" >"$BATS_TEST_TMPDIR/rules.json"
  export FAKE_RULES="$BATS_TEST_TMPDIR/rules.json"
}

# ago <seconds>: that long ago, in RFC 3339 with fractional seconds, as Grafana writes StartsAt.
ago() { jq -nr --argjson s "$1" '(now - $s | floor | todate | sub("Z$"; ".250Z"))'; }

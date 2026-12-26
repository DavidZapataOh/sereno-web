#!/usr/bin/env bash
# Runs grafana-rollback-contact-point.sh against a fake `curl` that plays Grafana's alerting provisioning API.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../grafana-rollback-contact-point.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin" "$work/store"
cat >"$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
method=GET out="" header="" url="" data="" connect="" max=""
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method="$2" && shift 2 ;;
    -o) out="$2" && shift 2 ;;
    -w) shift 2 ;;
    --connect-timeout) connect="$2" && shift 2 ;;
    --max-time) max="$2" && shift 2 ;;
    --data-binary) data="${2#@}" && shift 2 ;;
    -H)
      [[ "$2" != @* ]] || header="${2#@}"
      shift 2
      ;;
    -*) shift ;;
    *) url="$1" && shift ;;
  esac
done
printf '%s %s %s\n' "$method" "$url" "$connect/$max" >>"$FAKE_CURL_LOG"
respond() { printf '%s' "$2" >"$out"; printf '%s' "$1"; }
[ "$(cat "$header")" = "Authorization: Bearer $FAKE_GRAFANA_AUTH" ] || { respond 401 '{"message":"Unauthorized"}'; exit 0; }
api=https://example.grafana.net/api/v1/provisioning/contact-points
case "$method $url" in
  "GET $api?name=github-web-rollback")
    if [ -f "$FAKE_STORE/github-web-rollback" ]; then
      respond 200 "[$(jq -c '.settings.authorization_credentials = "[REDACTED]"' "$FAKE_STORE/github-web-rollback")]"
    else
      respond 200 '[]'
    fi
    ;;
  "POST $api" | "PUT $api/github-web-rollback")
    if [ -n "${FAKE_WRITE_FAIL:-}" ]; then
      respond 400 '{"message":"invalid settings"}'
      exit 0
    fi
    cp "$data" "$FAKE_STORE/github-web-rollback"
    respond 202 "$(cat "$data")"
    ;;
  *) respond 404 '{"message":"not found"}' ;;
esac
FAKE
chmod +x "$work/bin/curl"

export PATH="$work/bin:$PATH"
export FAKE_CURL_LOG="$work/curl.log" FAKE_STORE="$work/store"
export FAKE_GRAFANA_AUTH=glsa_not_a_real_grafana_token
export GRAFANA_URL=https://example.grafana.net/ GRAFANA_AUTH="$FAKE_GRAFANA_AUTH"
token=github_pat_not_a_real_token_0123456789

passed=0
failed=0

report() {
  if [ "$1" = ok ]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: $2"
  fi
}

reset() {
  rm -f "$work"/store/*
  : >"$FAKE_CURL_LOG"
  unset FAKE_WRITE_FAIL
}

run() {
  out="$(printf '%s\n' "$1" | bash "$script" "${@:2}" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

stored() { jq -e "$@" "$FAKE_STORE/github-web-rollback" >/dev/null; }
never_printed() { ! grep -q -- "$1" <<<"$out$(cat "$work/stderr")"; }

# First run: the contact point is created with the dispatch contract.
reset
run "$token"
expect 0 created "a new contact point"
check "posted once after one read" test "$(cut -d' ' -f1,2 "$FAKE_CURL_LOG")" = "GET https://example.grafana.net/api/v1/provisioning/contact-points?name=github-web-rollback
POST https://example.grafana.net/api/v1/provisioning/contact-points"
check "uid and name are the contract name" stored '.uid == "github-web-rollback" and .name == "github-web-rollback" and .type == "webhook"'
check "posts to sereno-web's dispatches" stored '.settings.url == "https://api.github.com/repos/DavidZapataOh/sereno-web/dispatches" and .settings.httpMethod == "POST"'
# shellcheck disable=SC2016 # jq variables, not shell ones
check "the token is a bearer credential, without its newline" stored --arg t "$token" '.settings.authorization_scheme == "Bearer" and .settings.authorization_credentials == $t'
check "the dispatch body: the alert, when it fired and its link" stored '.settings.payload.template == "{{ coll.Dict \"event_type\" \"web-slo-fast-burn\" \"client_payload\" (coll.Dict \"alert\" .CommonLabels.alertname \"fired_at\" (index .Alerts.Firing 0).StartsAt \"url\" (index .Alerts.Firing 0).GeneratorURL) | data.ToJSON }}"'
check "GitHub's REST headers" stored '.settings.headers == {"Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28"}'
check "a resolve never dispatches" stored '.disableResolveMessage == true'
check "the GitHub token is never printed" never_printed "$token"
check "the Grafana token is never printed" never_printed "$FAKE_GRAFANA_AUTH"
not_in_log() { ! grep -q -e "$token" -e "$FAKE_GRAFANA_AUTH" "$FAKE_CURL_LOG"; }
check "no token reaches curl's argv" not_in_log
check "every call has time limits" test "$(grep -vc ' 10/30$' "$FAKE_CURL_LOG")" -eq 0

# Second run: the same contact point is updated in place, so the script can rotate the token.
: >"$FAKE_CURL_LOG"
run "${token}_rotated"
expect 0 updated "an existing contact point"
check "updated by uid" grep -q '^PUT https://example.grafana.net/api/v1/provisioning/contact-points/github-web-rollback ' "$FAKE_CURL_LOG"
check "never created twice" test "$(grep -c '^POST' "$FAKE_CURL_LOG")" -eq 0
# shellcheck disable=SC2016 # jq variables, not shell ones
check "the new token is stored" stored --arg t "${token}_rotated" '.settings.authorization_credentials == $t'

# Grafana refuses the write.
reset
FAKE_WRITE_FAIL=1 run "$token"
expect 1 "" "a refused write"
check "the refusal says why" grep -q 'created failed: HTTP 400 invalid settings' "$work/stderr"

# A wrong Grafana token stops before any write.
reset
GRAFANA_AUTH=glsa_wrong run "$token"
expect 1 "" "a rejected Grafana token"
check "nothing written with a rejected token" test "$(grep -c -e '^POST' -e '^PUT' "$FAKE_CURL_LOG")" -eq 0

# Bad input never reaches Grafana.
reset
run ""
expect 2 "" "an empty token"
run "not a token; rm -rf /"
expect 2 "" "a value that is not a GitHub token"
check "a malformed value is not echoed" never_printed "rm -rf"
run "$token" extra-argument
expect 2 "" "an argument"
GRAFANA_AUTH="" run "$token"
expect 2 "" "without GRAFANA_AUTH"
check "Grafana is not called on bad input" test ! -s "$FAKE_CURL_LOG"

echo "$passed passed"
[ "$failed" -eq 0 ]

#!/usr/bin/env bats
# The rollback drill: drill-timeline.jq's verdict over the canary's result and the 5xx window, errors-window.jq
# over Caddy access logs recorded on a host, and canary-drill.sh end to end against the fake host
# (fake-host.bash) and a fake oha.

bats_require_minimum_version 1.5.0

setup() {
  load fake-host
  deploy="$BATS_TEST_DIRNAME/.."
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  logs="$BATS_TEST_DIRNAME/../../../infra/host/tests/fixtures"
  timeline="$deploy/jq/drill-timeline.jq"
  window="$deploy/jq/errors-window.jq"
  version=drill-0123456789abcdef0123456789abcdef01234567
  sha256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
}

# drill <canary result file> <errors json> [jq args]: the drill's verdict.
drill() {
  local canary="$1" errors="$2"
  shift 2
  jq -n --slurpfile canary "$canary" --argjson errors "$errors" '{canary: $canary[0], errors_5xx: $errors}' |
    jq -c -f "$timeline" "$@"
}

# rolled_back <seconds>: the recorded ROLLED_BACK result, rolled back after <seconds>.
rolled_back() {
  jq -c --argjson s "$1" '.rollback_seconds = $s' "$fixtures/canary-rolled-back.json" >"$BATS_TEST_TMPDIR/canary.json"
  echo "$BATS_TEST_TMPDIR/canary.json"
}

errors='{"count":40,"first":1795100475.2,"last":1795100663.9}'

# --- drill-timeline.jq ---

@test "drill: passes at 11 min, fails at 13 min" {
  run drill "$(rolled_back 660)" "$errors" --argjson max_rollback_seconds 720
  [ "$status" -eq 0 ]
  jq -e '.passed == true and .failures == [] and .rollback_seconds == 660' <<<"$output"

  run drill "$(rolled_back 780)" "$errors" --argjson max_rollback_seconds 720
  [ "$status" -eq 0 ]
  jq -e '.passed == false and .rollback_seconds == 780' <<<"$output"
  jq -e '.failures == ["rolled back after 780 s, more than 720 s"]' <<<"$output"
}

@test "drill: the limits default to 720 s for the rollback and 600 s of 5xx" {
  run drill "$(rolled_back 720)" '{"count":40,"first":1000,"last":1600}'
  jq -e '.passed == true and .limits == {rollback_seconds: 720, error_seconds: 600} and .error_seconds == 600' <<<"$output"

  run drill "$(rolled_back 721)" "$errors"
  jq -e '.passed == false' <<<"$output"
}

@test "drill: fails when canary errors last more than 600 s" {
  run drill "$(rolled_back 300)" '{"count":900,"first":1795100475.2,"last":1795101075.7}'

  [ "$status" -eq 0 ]
  jq -e '.passed == false and .error_seconds == 600.5' <<<"$output"
  jq -e '.failures == ["users got 5xx for 600.5 s, more than 600 s"]' <<<"$output"
}

@test "drill: PROMOTED is a failed drill" {
  run drill "$fixtures/canary-promoted.json" "$errors"

  [ "$status" -eq 0 ]
  jq -e '.passed == false and .status == "PROMOTED"' <<<"$output"
  jq -e '.failures | index("the faulty release was promoted") != null' <<<"$output"
}

@test "drill: ROLLBACK_FAILED or no result is a failed drill" {
  jq -c '.status = "ROLLBACK_FAILED" | .rollback_seconds = null' "$fixtures/canary-rolled-back.json" >"$BATS_TEST_TMPDIR/failed.json"
  run drill "$BATS_TEST_TMPDIR/failed.json" "$errors"
  jq -e '.passed == false and (.failures[0] | test("ended ROLLBACK_FAILED"))' <<<"$output"

  echo '{"status":"NO_RESULT","rollback":"done"}' >"$BATS_TEST_TMPDIR/none.json"
  run drill "$BATS_TEST_TMPDIR/none.json" "$errors"
  jq -e '.passed == false and (.failures[0] | test("ended NO_RESULT"))' <<<"$output"
}

@test "drill: no 5xx in the access log means the faulty release never served" {
  run drill "$(rolled_back 187)" '{"count":0,"first":null,"last":null}'

  jq -e '.passed == false and .error_seconds == null' <<<"$output"
  jq -e '.failures == ["the access log shows no 5xx: the faulty release never served"]' <<<"$output"
}

@test "drill: an access log that could not be read fails the drill" {
  run drill "$(rolled_back 187)" null

  jq -e '.passed == false and .failures == ["the access log could not be read"]' <<<"$output"
}

@test "drill: the report carries the canary's result" {
  run drill "$(rolled_back 187)" "$errors"

  jq -e --slurpfile canary "$BATS_TEST_TMPDIR/canary.json" '.canary == $canary[0] and .errors_5xx == 40' <<<"$output"
}

# --- errors-window.jq ---

window() {
  jq -ncR --argjson from "$1" --argjson to "$2" -f "$window" "${@:3}"
}

@test "errors window: counts the 5xx between from and to, with the first and the last" {
  run window 1795056223 1795056225 "$logs/access-healthy.log" "$logs/access-5xx.log"

  [ "$status" -eq 0 ]
  [ "$output" = '{"count":8,"first":1795056223.9759328,"last":1795056224.8770308}' ]
}

@test "errors window: 5xx outside the window do not count" {
  run window 1795056224.5 1795056300 "$logs/access-5xx.log"

  [ "$(jq .count <<<"$output")" -lt 8 ]
  jq -e '.first >= 1795056224.5' <<<"$output"

  run window 1795056300 1795056400 "$logs/access-5xx.log"
  [ "$output" = '{"count":0,"first":null,"last":null}' ]
}

@test "errors window: a 5xx without an upstream counts, and lines that are not access entries are skipped" {
  {
    echo 'not json'
    echo '{"level":"error","ts":1795056230.1,"msg":"no upstreams available"}'
    jq -c '.ts = 1795056231.5 | .status = 503 | del(.upstream)' <(head -1 "$logs/access-healthy.log")
    printf '{"ts":1795056232.0,"status":5'
  } >"$BATS_TEST_TMPDIR/access.log"

  run window 1795056200 1795056300 "$BATS_TEST_TMPDIR/access.log"

  [ "$output" = '{"count":1,"first":1795056231.5,"last":1795056231.5}' ]
}

# --- canary-drill.sh ---

# The staging host: writing drill.env, the canary (which logs 5xx to the host's access log as it goes, then
# answers $CANARY_RESULT) and the errors window (run for real, on that log). A fake oha logs its arguments and
# load until terminated (20 s at most).
drill_host() {
  fake_host staging
  export ACCESS_LOG="$BATS_TEST_TMPDIR/access.log" CANARY_RESULT="$fixtures/canary-rolled-back.json"
  : >"$ACCESS_LOG"
  cat >"$FAKE_RUN" <<'EOF'
#!/usr/bin/env bash
case "$1" in
  "sereno-deploy canary api "*)
    for status in 200 500 200 503; do
      jq -nc --argjson ts "$(date +%s)" --argjson status "$status" '{ts: $ts, status: $status, upstream: "127.0.0.1:8082"}' >>"$ACCESS_LOG"
    done
    fake-invocation 1 "$CANARY_RESULT" ;;
  *"/var/log/caddy/access.log"*)
    out="$(mktemp)"
    code=0
    bash -c "${1//\/var\/log\/caddy\/access.log/$ACCESS_LOG}" >"$out" 2>"$out.err" || code=$?
    fake-invocation "$code" "$out" "$(cat "$out.err")" ;;
  *) [ -n "${HOST_FAILS:-}" ] && fake-invocation 1 || fake-invocation 0 ;;
esac
EOF
  cat >"$fakes/oha" <<'EOF'
#!/usr/bin/env bash
echo "oha $*" >>"$CALLS"
trap 'echo "oha stopped" >>"$CALLS"; exit 143' TERM
# At most 20 s, so a drill that never stops it fails instead of hanging.
for _ in $(seq 200); do sleep 0.1; done
echo "oha finished" >>"$CALLS"
EOF
  chmod +x "$FAKE_RUN" "$fakes/oha"
}

@test "drill script: a faulty release rolled back in time passes, and the report is kept" {
  drill_host

  run --separate-stderr "$deploy/canary-drill.sh" "$version" "$sha256" "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 0 ]
  jq -e '.passed == true and .status == "ROLLED_BACK" and .errors_5xx == 2' "$BATS_TEST_TMPDIR/out/drill.json"
  [ "$(jq -c . "$BATS_TEST_TMPDIR/out/drill.json")" = "$output" ]
  [ "$(sed -n 1p "$COMMANDS")" = "printf 'FAULT_5XX_RATIO=0.05\n' >/etc/sereno/drill.env" ]
  [ "$(sed -n 2p "$COMMANDS")" = "sereno-deploy canary api $version $sha256" ]
  [ "$(tail -1 "$COMMANDS")" = "rm -f /etc/sereno/drill.env" ]
  grep -qx "oha -z 20m -q 50 --no-tui https://api.staging.sereno.finance/readyz" "$CALLS"
  # Stopped, not run out (a TERM before its trap is set leaves no line either).
  [ "$(grep -c 'oha finished' "$CALLS")" -eq 0 ]
}

@test "drill script: the faulty release promoted fails the drill" {
  drill_host
  export CANARY_RESULT="$fixtures/canary-promoted.json"

  run --separate-stderr "$deploy/canary-drill.sh" "$version" "$sha256" "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  jq -e '.passed == false and .status == "PROMOTED"' <<<"$output"
  [ "$(tail -1 "$COMMANDS")" = "rm -f /etc/sereno/drill.env" ]
  # Stopped, not run out (a TERM before its trap is set leaves no line either).
  [ "$(grep -c 'oha finished' "$CALLS")" -eq 0 ]
}

@test "drill script: faults that cannot be switched on stop the drill before any canary" {
  drill_host
  export HOST_FAILS=1

  run --separate-stderr "$deploy/canary-drill.sh" "$version" "$sha256" "$BATS_TEST_TMPDIR/out"

  [ "$status" -eq 1 ]
  [ "$(grep -c 'sereno-deploy canary' "$COMMANDS")" -eq 0 ]
  [ "$(grep -c '^oha ' "$CALLS")" -eq 0 ]
  [ "$(tail -1 "$COMMANDS")" = "rm -f /etc/sereno/drill.env" ]
}

@test "drill script: only drill builds, in staging" {
  drill_host

  for args in "0123456789abcdef0123456789abcdef01234567 $sha256 out" "drill-abc $sha256 out" "$version $sha256"; do
    run "$deploy/canary-drill.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done
  [ ! -s "$CALLS" ]

  run "$deploy/canary-drill.sh" "$version" "$sha256" "$BATS_TEST_TMPDIR/out"
  [ "$status" -eq 0 ]
  grep -qx 'aws ssm get-parameter --name /sereno/staging/host/instance_id --query Parameter.Value --output text' "$CALLS"
}

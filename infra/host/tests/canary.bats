#!/usr/bin/env bats
# The canary's decisions: the verdict over Caddy's access log, the idle port in Caddy's live config and the
# Grafana gate, each a jq filter run on recorded inputs; then canary.sh end to end, against fake curl,
# systemctl, aws and sleep commands placed first on PATH. Each fake sleep of a minute appends one recorded
# access log to the log the canary reads.

setup() {
  root="$BATS_TEST_DIRNAME/../../.."
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  rules="$root/scripts/deploy/test/fixtures"
  verdict="$root/infra/host/jq/canary-verdict.jq"
  idle="$root/infra/host/jq/idle-port.jq"
  gate="$root/scripts/deploy/jq/grafana-alerts-ok.jq"
}

verdict() {
  jq -c --arg new 127.0.0.1:8082 --arg old 127.0.0.1:8081 -s -f "$verdict" "$@"
}

# --- canary-verdict.jq ---

@test "verdict: 5xx over 1% on the new upstream rolls back" {
  run verdict "$fixtures/access-5xx.log"

  [ "$status" -eq 0 ]
  [[ "$output" == *'"verdict":"ROLLBACK"'* ]]
  [ "$(jq -r '.new.requests, .new.error_rate' <<<"$output" | paste -sd' ' -)" = "40 0.2" ]
}

@test "verdict: p99 over twice the old one rolls back" {
  run verdict "$fixtures/access-slow.log"

  [ "$status" -eq 0 ]
  [[ "$output" == *'"verdict":"ROLLBACK"'* ]]
  jq -e '.new.error_rate == 0 and .new.p99_ms > 2 * .old.p99_ms and .new.p99_ms > 50' <<<"$output"
}

@test "verdict: healthy canary promotes" {
  run verdict "$fixtures/access-healthy.log"

  [ "$status" -eq 0 ]
  [[ "$output" == *'"verdict":"PROMOTE"'* ]]
  jq -e '.new.requests == 40 and .old.requests == 40 and .new.error_rate == 0 and (.reason | type) == "string"' <<<"$output"
}

# Read with the upstreams swapped, the recorded 8081 is more than twice as slow as 8082, yet under 50 ms.
@test "verdict: latency under the floor never rolls back, however it compares with the old one" {
  swapped() { jq -c --arg new 127.0.0.1:8081 --arg old 127.0.0.1:8082 -s -f "$verdict" "$@" "$fixtures/access-healthy.log"; }

  run swapped
  [[ "$output" == *'"verdict":"PROMOTE"'* ]]
  jq -e '.new.p99_ms > 2 * .old.p99_ms and .new.p99_ms < 50' <<<"$output"

  run swapped --argjson p99_floor_ms 1
  [[ "$output" == *'"verdict":"ROLLBACK"'* ]]
}

@test "verdict: insufficient_traffic without errors" {
  run verdict "$fixtures/access-sparse.log"

  [ "$status" -eq 0 ]
  [[ "$output" == *'"verdict":"INSUFFICIENT_TRAFFIC"'* ]]
  jq -e '.new.requests == 10 and .new.requests < 20' <<<"$output"
}

@test "verdict: one 5xx in little traffic decides anyway" {
  first="$(grep -n '"upstream":"127.0.0.1:8082"' "$fixtures/access-sparse.log" | head -1 | cut -d: -f1)"
  awk -v n="$first" 'NR == n { sub(/"status":200/, "\"status\":503") } { print }' "$fixtures/access-sparse.log" >"$BATS_TEST_TMPDIR/one-5xx.log"

  run verdict "$BATS_TEST_TMPDIR/one-5xx.log"

  [[ "$output" == *'"verdict":"ROLLBACK"'* ]]
}

@test "verdict: min_requests is an argument" {
  run verdict --argjson min_requests 10 "$fixtures/access-sparse.log"

  [[ "$output" == *'"verdict":"PROMOTE"'* ]]
}

# A text/event-stream response lasts as long as its stream: errors count, latency does not.
@test "verdict: streams stay out of the latency" {
  grep '"upstream":"127.0.0.1:8082"' "$fixtures/access-healthy.log" | head -5 |
    jq -c '.duration = 600 | .resp_headers["Content-Type"] = ["text/event-stream"] | .stream = true' >"$BATS_TEST_TMPDIR/streams.log"
  cat "$fixtures/access-healthy.log" "$BATS_TEST_TMPDIR/streams.log" >"$BATS_TEST_TMPDIR/with-streams.log"

  run verdict "$BATS_TEST_TMPDIR/with-streams.log"

  [[ "$output" == *'"verdict":"PROMOTE"'* ]]
  jq -e '.new.requests == 45 and .new.p99_ms < 50' <<<"$output"
}

@test "verdict: no line for the old upstream leaves only the floor" {
  grep -v '"upstream":"127.0.0.1:8081"' "$fixtures/access-healthy.log" >"$BATS_TEST_TMPDIR/new-only.log"

  run verdict "$BATS_TEST_TMPDIR/new-only.log"

  [[ "$output" == *'"verdict":"PROMOTE"'* ]]
  jq -e '.old == {requests: 0, error_rate: null, p99_ms: null}' <<<"$output"
}

# --- idle-port.jq ---

@test "idle port is the one with weight 0" {
  run jq -r -f "$idle" "$fixtures/config-8081-live.json"
  [ "$status" -eq 0 ]
  [ "$output" = "8082" ]

  run jq -r -f "$idle" "$fixtures/config-8082-live.json"
  [ "$status" -eq 0 ]
  [ "$output" = "8081" ]
}

@test "no idle port while traffic is split or nothing serves" {
  for weights in '[90, 10]' '[0, 0]'; do
    jq --argjson w "$weights" '(.. | objects | select(.policy? == "weighted_round_robin") | .weights) = $w' \
      "$fixtures/config-8081-live.json" >"$BATS_TEST_TMPDIR/config.json"
    run jq -r -f "$idle" "$BATS_TEST_TMPDIR/config.json"
    [ "$status" -ne 0 ] || { echo "idle port with $weights: $output"; false; }
  done
}

# --- grafana-alerts-ok.jq ---

gate() {
  jq -e --argjson rules '["unverified-figures","api-down"]' -f "$gate" "$@"
}

@test "grafana: normal rules pass" {
  run gate --arg env prod "$rules/rules-normal.json"
  [ "$status" -eq 0 ]
}

@test "grafana: a firing rule blocks" {
  run gate --arg env prod "$rules/rules-firing.json"
  [ "$status" -ne 0 ]
  [[ "$output" == *'api-down'*'firing'* ]]
}

# No data is OK by design: the rules map it to Normal, and unverified-figures has no data until figures exist.
@test "grafana: nodata passes" {
  run gate --arg env prod "$rules/rules-nodata.json"
  [ "$status" -eq 0 ]
}

@test "grafana: another environment's firing rule does not block" {
  run gate --arg env staging "$rules/rules-firing.json"
  [ "$status" -eq 0 ]
}

@test "grafana: pending, an evaluation error or a paused rule blocks" {
  for change in '.state = "pending"' '.health = "error"' '.isPaused = true' '.state = "recovering"'; do
    jq "(.data.groups[].rules[] | select(.name == \"unverified-figures\" and .labels.sereno_env == \"prod\")) |= ($change)" \
      "$rules/rules-normal.json" >"$BATS_TEST_TMPDIR/rules.json"
    run gate --arg env prod "$BATS_TEST_TMPDIR/rules.json"
    [ "$status" -ne 0 ] || { echo "passed with $change"; false; }
  done
}

@test "grafana: a missing rule blocks" {
  run jq -e --argjson rules '["unverified-figures","api-down","no-such-rule"]' --arg env prod -f "$gate" "$rules/rules-normal.json"
  [ "$status" -ne 0 ]
  [[ "$output" == *'no-such-rule'* ]]
}

@test "grafana: a response that is not a successful rules list blocks" {
  echo '{"status":"error","error":"unauthorized"}' >"$BATS_TEST_TMPDIR/error.json"
  run gate --arg env prod "$BATS_TEST_TMPDIR/error.json"
  [ "$status" -ne 0 ]
  [[ "$output" == *unauthorized* ]]
}

@test "grafana: the environment is required" {
  run gate "$rules/rules-normal.json"
  [ "$status" -ne 0 ]
}

# --- canary.sh ---

# A host where 8081 serves (or 8082, with LIVE=8082) and v1 is installed: fake commands log to $CALLS.
host() {
  live="${1:-8081}"
  idle_port=$((live == 8081 ? 8082 : 8081))
  fakes="$BATS_TEST_TMPDIR/bin"
  export SERENO_ROOT="$BATS_TEST_TMPDIR/opt" STATE="$BATS_TEST_TMPDIR/state" CALLS="$BATS_TEST_TMPDIR/calls"
  export CADDY_WEIGHTS="$STATE/weights.env" CADDY_ACCESS_LOG="$STATE/access.log" CADDY_ADMIN_SOCKET="$STATE/admin.sock"
  export CANARY_STATE="$STATE/lib/canary.state" SERENO_DEPLOY_LOCK="$STATE/deploy.lock"
  export SERENO_JQ_DIR="$BATS_TEST_TMPDIR/jq" SERENO_ENV=prod GRAFANA_URL=https://example.grafana.net
  export GRAFANA_TOKENS_SECRET_ID=arn:aws:secretsmanager:us-east-1:111111111111:secret:sereno/prod/grafana/tokens-AbCdEf
  export CONFIG_FIXTURE="$fixtures/config-8081-live.json" RULES="$rules/rules-normal.json" TRAFFIC="$fixtures/access-healthy.log"
  mkdir -p "$fakes" "$STATE" "$SERENO_ROOT/api/v1" "$SERENO_ROOT/api/v2" "$SERENO_JQ_DIR"
  cp "$root"/infra/host/jq/*.jq "$root"/scripts/deploy/jq/*.jq "$SERENO_JQ_DIR/"
  printf '#!/bin/sh\n' >"$SERENO_ROOT/api/v1/api"
  printf '#!/bin/sh\n' >"$SERENO_ROOT/api/v2/api"
  chmod +x "$SERENO_ROOT/api/v1/api" "$SERENO_ROOT/api/v2/api"
  ln -s v1 "$SERENO_ROOT/api/$live"
  printf 'W8081=%s\nW8082=%s\n' $((live == 8081 ? 100 : 0)) $((live == 8081 ? 0 : 100)) >"$CADDY_WEIGHTS"
  : >"$CALLS" && : >"$CADDY_ACCESS_LOG" && echo 0 >"$STATE/minute"
  reload_caddy

  # Reload: Caddy's live config takes the weights in weights.env, noted in $STATE/applied, except for the
  # reloads numbered in $RELOAD_FAIL (which fail) and $RELOAD_NOOP (which succeed without applying them).
  # 8082 stops being active from minute $NEW_DOWN_AT; $DOWN_PORT never is.
  cat >"$fakes/systemctl" <<'EOF'
#!/usr/bin/env bash
echo "systemctl $*" >>"$CALLS"
minute="$(cat "$STATE/minute")"
case "$*" in
  "is-active --quiet otelcol.service") [ -z "${OTELCOL_DOWN:-}" ] ;;
  "is-active --quiet sereno-api@${DOWN_PORT:-none}.service") exit 3 ;;
  "is-active --quiet sereno-api@8082.service") [ -z "${NEW_DOWN_AT:-}" ] || [ "$minute" -lt "$NEW_DOWN_AT" ] ;;
  "reload caddy.service")
    reload=$(($(cat "$STATE/reloads" 2>/dev/null || echo 0) + 1)) && echo "$reload" >"$STATE/reloads"
    case " ${RELOAD_FAIL:-} " in *" $reload "*) exit 1 ;; esac
    case " ${RELOAD_NOOP:-} " in *" $reload "*) exit 0 ;; esac
    . "$CADDY_WEIGHTS" && echo "$W8081/$W8082" >>"$STATE/applied" && jq --argjson w "[$W8081, $W8082]" \
      '(.. | objects | select(.policy? == "weighted_round_robin") | .weights) = $w' "$CONFIG_FIXTURE" >"$STATE/config.json" ;;
esac
EOF
  # The admin socket serves the live config. /readyz is asked with the pinned flags and answers unless
  # READY_FAIL, from minute $READY_FAIL_AT or in the minutes $READY_BLIP_AT (those three for 8082), or on port
  # $READY_FAIL_PORT. Grafana serves $RULES
  # ($RULES_LATER from minute $RULES_AT; unreachable from minute $GRAFANA_DOWN_AT), only with the read token as
  # a header from stdin.
  cat >"$fakes/curl" <<'EOF'
#!/usr/bin/env bash
echo "curl $*" >>"$CALLS"
case "$*" in
  *"--unix-socket $CADDY_ADMIN_SOCKET http://localhost/config/"*) cat "$STATE/config.json" ;;
  *"http://127.0.0.1:"*"/readyz"*)
    case "$*" in
      "-fs -o /dev/null --max-time 2 http://127.0.0.1:"*) ;;
      "-fs -o /dev/null --max-time 5 --retry 2 --retry-delay 1 --retry-all-errors http://127.0.0.1:"*) ;;
      *) echo "unpinned readyz flags: $*" >>"$CALLS" && exit 99 ;;
    esac
    minute="$(cat "$STATE/minute")"
    [[ "$*" != *":${READY_FAIL_PORT:-none}/readyz" ]] || exit 22
    [[ "$*" == *":8082/readyz" ]] || exit 0
    case " ${READY_BLIP_AT:-} " in *" $minute "*) exit 22 ;; esac
    [ -z "${READY_FAIL:-}" ] &&
      { [ -z "${READY_FAIL_AT:-}" ] || [ "$minute" -lt "$READY_FAIL_AT" ]; } ;;
  *"-K - $GRAFANA_URL/api/prometheus/grafana/api/v1/rules"*)
    grep -qx 'header = "Authorization: Bearer glsa_readtoken0123456789abcdef"' || exit 22
    minute="$(cat "$STATE/minute")"
    [ -z "${GRAFANA_DOWN_AT:-}" ] || [ "$minute" -lt "$GRAFANA_DOWN_AT" ] || exit 28
    if [ -n "${RULES_AT:-}" ] && [ "$minute" -ge "$RULES_AT" ]; then cat "$RULES_LATER"; else cat "$RULES"; fi ;;
  *) exit 7 ;;
esac
EOF
  cat >"$fakes/aws" <<'EOF'
#!/usr/bin/env bash
echo "aws $*" >>"$CALLS"
[ "$*" = "secretsmanager get-secret-value --secret-id $GRAFANA_TOKENS_SECRET_ID --query SecretString --output text" ] || exit 1
echo '{"api_token":"glc_writetoken0123456789abcdef","alerting_read_token":"glsa_readtoken0123456789abcdef"}'
EOF
  # A minute of traffic: $TRAFFIC (or $TRAFFIC_LATER from minute $TRAFFIC_AT) appended to the access log.
  # The deploy lock (fd 9) must not reach it.
  cat >"$fakes/sleep" <<'EOF'
#!/usr/bin/env bash
echo "sleep $*" >>"$CALLS"
if { true >&9; } 2>/dev/null; then echo "sleep $* holds fd 9" >>"$CALLS"; fi
# With REAL_SLEEP_2, a retry's two seconds take one real second, so elapsed time shows.
if [ "$1" = 2 ] && [ -n "${REAL_SLEEP_2:-}" ]; then /bin/sleep 1; fi
[ "$1" = 60 ] || exit 0
minute=$(($(cat "$STATE/minute") + 1)) && echo "$minute" >"$STATE/minute"
# Caddy rolls the log at minute $ROLL_AT: the minute's lines start a new file.
[ "$minute" != "${ROLL_AT:-}" ] || : >"$CADDY_ACCESS_LOG"
if [ -n "${TRAFFIC_AT:-}" ] && [ "$minute" -ge "$TRAFFIC_AT" ]; then cat "$TRAFFIC_LATER"; else cat "$TRAFFIC"; fi >>"$CADDY_ACCESS_LOG"
EOF
  cat >"$fakes/flock" <<'EOF'
#!/bin/sh
echo "flock $*" >>"$CALLS"
[ -z "${LOCKED:-}" ]
EOF
  chmod +x "$fakes"/*
  PATH="$fakes:$PATH"
}

reload_caddy() {
  . "$CADDY_WEIGHTS" && jq --argjson w "[$W8081, $W8082]" \
    '(.. | objects | select(.policy? == "weighted_round_robin") | .weights) = $w' "$CONFIG_FIXTURE" >"$STATE/config.json"
}

# Runs the canary as sereno-deploy does: with the deploy lock open on fd 9.
canary() {
  run bash -c 'exec 9>"$STATE/deploy.lock" && exec bash "$1" "${2:-v2}"' _ "$root/infra/host/canary.sh" "$@"
}

calls() {
  grep -Ec "$1" "$CALLS" || true
}

weights() {
  (. "$CADDY_WEIGHTS" && echo "$W8081/$W8082")
}

@test "canary: a healthy release is promoted and the old instance stopped" {
  host

  canary

  [ "$status" -eq 0 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "PROMOTED" and .rollback_seconds == null and (.started_at | test("^\\d{4}-\\d\\d-\\d\\dT\\d\\d:\\d\\d:\\d\\dZ$")) and (.finished_at | type) == "string"' <<<"$json"
  # Ten minutes at 10 %, the traffic verdict from the third, then fifteen at 100 %, from the third again.
  jq -e '[.verdicts[] | select(.phase == "canary")] | length == 10' <<<"$json"
  jq -e '[.verdicts[] | select(.phase == "full")] | length == 15' <<<"$json"
  jq -e '[.verdicts[] | .verdict // "none"] == ["none", "none"] + [range(8) | "PROMOTE"] + ["none", "none"] + [range(13) | "PROMOTE"]' <<<"$json"
  jq -e 'all(.verdicts[]; .alerts_ok == true)' <<<"$json"
  # The full phase judges the new release's traffic since that phase began, against the old release's
  # baseline from the canary phase (ten minutes of 40 requests), whatever the old one logs afterwards.
  jq -e '[.verdicts[] | select(.phase == "full" and .verdict != null) | .new.requests][0] == 120' <<<"$json"
  jq -e '[.verdicts[] | select(.phase == "full" and .verdict != null) | .old.requests] | all(. == 400)' <<<"$json"
  [ "$(weights)" = "0/100" ]
  [ "$(readlink "$SERENO_ROOT/api/8082")" = v2 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  grep -qx 'systemctl enable sereno-api@8082.service' "$CALLS"
  grep -qx 'systemctl restart sereno-api@8082.service' "$CALLS"
  grep -qx 'systemctl disable --now sereno-api@8081.service' "$CALLS"
  [ "$(grep -c '^systemctl reload caddy.service' "$CALLS")" -eq 2 ]
  # The read token travels on stdin, never in argv.
  [ "$(calls readtoken)" -eq 0 ]
  [ "$(calls 'holds fd 9')" -eq 0 ]
  [ "$(calls 'unpinned readyz flags')" -eq 0 ]
  [ "$(calls 'max-time 5 --retry 2 --retry-delay 1 --retry-all-errors http://127.0.0.1:8082/readyz')" -eq 25 ]
  [ ! -e "$CANARY_STATE" ]
}

@test "canary: 90/10 during the canary, then 0/100" {
  host

  canary

  [ "$status" -eq 0 ]
  [ "$(paste -sd' ' "$STATE/applied")" = "90/10 0/100" ]
}

@test "canary: the new release runs on the idle port, whichever it is" {
  host 8082

  canary

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v2 ]
  grep -qx 'systemctl disable --now sereno-api@8082.service' "$CALLS"
  [ "$(weights)" = "100/0" ]
}

@test "canary: 5xx on the new release rolls back at the third minute" {
  host
  export TRAFFIC="$fixtures/access-5xx.log"

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and (.rollback_seconds | type) == "number" and .rollback_seconds >= 0' <<<"$json"
  jq -e '.verdicts | length == 3 and .[-1].verdict == "ROLLBACK" and .[-1].phase == "canary"' <<<"$json"
  [ "$(weights)" = "100/0" ]
  grep -qx 'systemctl disable --now sereno-api@8082.service' "$CALLS"
  [ "$(calls '(enable|disable|restart|stop|start) .*sereno-api@8081')" -eq 0 ]
  [ "$(grep -c '^systemctl reload caddy.service' "$CALLS")" -eq 2 ]
}

@test "canary: a slow release rolls back" {
  host
  export TRAFFIC="$fixtures/access-slow.log"

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].verdict == "ROLLBACK"' <<<"$(tail -1 <<<"$output")"
}

@test "canary: a Grafana rule firing mid-canary rolls back at once" {
  host
  export RULES_AT=2 RULES_LATER="$rules/rules-firing.json"

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and (.verdicts | length) == 2 and .verdicts[-1].alerts_ok == false' <<<"$json"
  jq -e '.verdicts[-1].reason | test("api-down")' <<<"$json"
  [ "$(weights)" = "100/0" ]
}

@test "canary: a failure during the full phase goes back to the old instance, still running" {
  host
  export TRAFFIC_AT=14 TRAFFIC_LATER="$fixtures/access-5xx.log"

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].phase == "full" and .verdicts[-1].verdict == "ROLLBACK"' <<<"$json"
  [ "$(weights)" = "100/0" ]
  [ "$(calls '(enable|disable|restart|stop|start) .*sereno-api@8081')" -eq 0 ]
  grep -qx 'systemctl disable --now sereno-api@8082.service' "$CALLS"
}

# In the full phase the old instance has no traffic: its latency baseline is the canary phase's.
@test "canary: the full phase compares with the old instance's latency from the canary phase" {
  host
  grep '"upstream":"127.0.0.1:8082"' "$fixtures/access-healthy.log" >"$BATS_TEST_TMPDIR/new-only.log"
  export TRAFFIC_AT=11 TRAFFIC_LATER="$BATS_TEST_TMPDIR/new-only.log"

  canary

  [ "$status" -eq 0 ]
  jq -e '[.verdicts[] | select(.phase == "full" and .verdict != null) | .old.requests] | all(. == 400)' <<<"$(tail -1 <<<"$output")"
}

@test "canary: little traffic goes on to the full phase and is promoted after its observation" {
  host
  # One request for each release a minute: under 20 for either in any phase.
  { grep -m1 '"upstream":"127.0.0.1:8081"' "$fixtures/access-sparse.log"
    grep -m1 '"upstream":"127.0.0.1:8082"' "$fixtures/access-sparse.log"; } >"$BATS_TEST_TMPDIR/quiet.log"
  export TRAFFIC="$BATS_TEST_TMPDIR/quiet.log"

  canary

  [ "$status" -eq 0 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "PROMOTED"' <<<"$json"
  jq -e '[.verdicts[] | .verdict // empty] | length == 21 and all(. == "INSUFFICIENT_TRAFFIC")' <<<"$json"
  [ "$(weights)" = "0/100" ]
}

@test "canary: a log Caddy rolls mid-phase is read from its start" {
  host
  export ROLL_AT=5

  canary

  [ "$status" -eq 0 ]
  jq -e '[.verdicts[] | select(.phase == "canary" and .verdict != null) | .new.requests] == [120, 160, 200, 240, 280, 320, 360, 400]' <<<"$(tail -1 <<<"$output")"
}

@test "canary: a release that never gets ready is stopped before it takes traffic" {
  host
  export READY_FAIL=1

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and .rollback_seconds == 0 and .verdicts == []' <<<"$json"
  [ "$(weights)" = "100/0" ]
  [ "$(calls '^systemctl reload caddy')" -eq 0 ]
  grep -qx 'systemctl disable --now sereno-api@8082.service' "$CALLS"
  # 120 s at most: 60 attempts two seconds apart.
  [ "$(grep -c '/readyz' "$CALLS")" -eq 60 ]
  [ "$(grep -c '^sleep 2$' "$CALLS")" -eq 59 ]
}

@test "canary: refuses to start while a Grafana rule fires, touching nothing" {
  host
  export RULES="$rules/rules-firing.json"

  canary

  [ "$status" -eq 1 ]
  [[ "$output" == *api-down* ]]
  [ "$(calls '^systemctl (enable|restart|reload|disable)')" -eq 0 ]
  [ ! -e "$SERENO_ROOT/api/8082" ]
}

@test "canary: refuses to start while the Collector is down, since the rules would be blind" {
  host
  export OTELCOL_DOWN=1

  canary

  [ "$status" -eq 1 ]
  [ "$(calls '^systemctl (enable|restart|reload|disable)')" -eq 0 ]
}

@test "canary: refuses to start when weights.env disagrees with Caddy's live config" {
  host
  printf 'W8081=0\nW8082=100\n' >"$CADDY_WEIGHTS"

  canary

  [ "$status" -eq 1 ]
  [ "$(calls '^systemctl (enable|restart|reload|disable)')" -eq 0 ]
}

@test "canary: refuses to start while traffic is split" {
  host
  printf 'W8081=90\nW8082=10\n' >"$CADDY_WEIGHTS" && reload_caddy

  canary

  [ "$status" -eq 1 ]
  [ "$(calls '^systemctl (enable|restart|reload|disable)')" -eq 0 ]
}

@test "canary: refuses to start without the Grafana read token" {
  host
  sed -i.bak 's/,"alerting_read_token":"glsa_readtoken0123456789abcdef"//' "$BATS_TEST_TMPDIR/bin/aws"

  canary

  [ "$status" -eq 1 ]
  [[ "$output" == *alerting_read_token* ]]
  [ "$(calls '^systemctl (enable|restart|reload|disable)')" -eq 0 ]
}

@test "canary: Grafana unreachable mid-canary fails closed" {
  host
  export GRAFANA_DOWN_AT=4

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and (.verdicts | length) == 4' <<<"$(tail -1 <<<"$output")"
  [ "$(weights)" = "100/0" ]
}

@test "canary: terminated mid-canary, it rolls back before exiting" {
  host
  # The fourth minute's sleep terminates the canary, as an SSM command timeout would.
  cat >>"$BATS_TEST_TMPDIR/bin/sleep" <<'EOF'
[ "$minute" -lt 4 ] || kill -TERM "$PPID"
EOF

  canary

  [ "$status" -ne 0 ]
  jq -e '.status == "ROLLED_BACK"' <<<"$(tail -1 <<<"$output")"
  [ "$(weights)" = "100/0" ]
  grep -qx 'systemctl disable --now sereno-api@8082.service' "$CALLS"
}

# --- canary.sh: what the access log cannot show ---

# Lines as Caddy logs a request no upstream could take: no upstream, 503.
upstreamless() {
  grep '"upstream":"127.0.0.1:8082"' "$fixtures/access-healthy.log" |
    jq -c 'del(.upstream) | .status = 503' >"$BATS_TEST_TMPDIR/no-upstream.log"
  echo "$BATS_TEST_TMPDIR/no-upstream.log"
}

@test "canary: 503s without an upstream in the full phase roll back" {
  host
  export TRAFFIC_AT=11 TRAFFIC_LATER="$(upstreamless)"

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].phase == "full" and .verdicts[-1].verdict == "ROLLBACK"' <<<"$json"
  jq -e '.verdicts[-1].new.error_rate == 1' <<<"$json"
  [ "$(weights)" = "100/0" ]
}

@test "canary: 503s without an upstream in the canary phase count against the new release" {
  host
  cat "$fixtures/access-healthy.log" "$(upstreamless)" >"$BATS_TEST_TMPDIR/mixed.log"
  export TRAFFIC="$BATS_TEST_TMPDIR/mixed.log"

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].phase == "canary" and .verdicts[-1].new.requests == 240' <<<"$(tail -1 <<<"$output")"
}

@test "canary: a new instance that stops running rolls back" {
  host
  export NEW_DOWN_AT=4

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and (.verdicts | length) == 4 and (.verdicts[-1].reason | test("not running"))' <<<"$json"
}

@test "canary: a new instance whose /readyz fails in the full phase rolls back" {
  host
  export READY_FAIL_AT=12

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  # It failed at minutes 12 and 13 (the full phase's second and third).
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].phase == "full" and .verdicts[-1].minute == 3' <<<"$json"
  jq -e '.verdicts[-1].reason | test("readyz in two consecutive minutes")' <<<"$json"
  [ "$(weights)" = "100/0" ]
}

@test "canary: a minute without /readyz is tolerated, as long as the next one answers" {
  host
  export READY_BLIP_AT="12 14"

  canary

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED"' <<<"$(tail -1 <<<"$output")"
}

@test "canary: traffic that stops reaching the new release in the full phase is not promoted" {
  host
  export TRAFFIC_AT=11 TRAFFIC_LATER=/dev/null

  canary

  [ "$status" -eq 1 ]
  json="$(tail -1 <<<"$output")"
  jq -e '.status == "ROLLED_BACK" and .verdicts[-1].verdict == "ROLLBACK" and (.verdicts[-1].reason | test("fewer than 20"))' <<<"$json"
  [ "$(weights)" = "100/0" ]
  [ "$(calls '(enable|disable|restart|stop|start) .*sereno-api@8081')" -eq 0 ]
}

# --- canary.sh: Caddy's reloads ---

@test "canary: a rollback reload that fails is retried" {
  host
  export TRAFFIC="$fixtures/access-5xx.log" RELOAD_FAIL=2

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK"' <<<"$(tail -1 <<<"$output")"
  [ "$(calls '^systemctl reload caddy')" -eq 3 ]
  [ "$(calls '^systemctl disable --now sereno-api@8082.service$')" -eq 1 ]
}

@test "canary: when Caddy will not take traffic back, the new instance keeps running" {
  host
  export TRAFFIC="$fixtures/access-5xx.log" RELOAD_FAIL="2 3 4"

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLBACK_FAILED" and .rollback_seconds == null' <<<"$(tail -1 <<<"$output")"
  [[ "$output" == *"ROLLBACK FAILED"* ]]
  [ "$(calls 'disable --now sereno-api@8082')" -eq 0 ]
  [ "$(cat "$CANARY_STATE")" = "8081 8082" ]
}

@test "canary: weights Caddy accepts but does not run count as a failed shift" {
  host
  export RELOAD_NOOP="1 2 3"

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and .verdicts == []' <<<"$(tail -1 <<<"$output")"
  [ "$(weights)" = "100/0" ]
  [ "$(calls '^systemctl disable --now sereno-api@8082.service$')" -eq 1 ]
  [ ! -e "$CANARY_STATE" ]
}

# --- canary.sh: a canary killed with SIGKILL ---

@test "canary: refuses to start while an interrupted canary is left" {
  host
  mkdir -p "$(dirname "$CANARY_STATE")" && echo "8081 8082" >"$CANARY_STATE"

  canary

  [ "$status" -eq 1 ]
  [[ "$output" == *"sereno-deploy rollback api"* ]]
  [ "$(calls '^(systemctl|aws|curl)')" -eq 0 ]
}

@test "rollback: puts all traffic back on the old instance and stops the new one" {
  host
  printf 'W8081=90\nW8082=10\n' >"$CADDY_WEIGHTS" && reload_caddy
  mkdir -p "$(dirname "$CANARY_STATE")" && echo "8081 8082" >"$CANARY_STATE"

  canary rollback

  [ "$status" -eq 0 ]
  [ "$(weights)" = "100/0" ]
  [ "$(jq -c '.. | objects | select(.policy? == "weighted_round_robin") | .weights' "$STATE/config.json")" = "[100,0]" ]
  [ "$(calls '^systemctl disable --now sereno-api@8082.service$')" -eq 1 ]
  [ "$(calls '(enable|disable|restart|stop|start) .*sereno-api@8081')" -eq 0 ]
  [ ! -e "$CANARY_STATE" ]
}

@test "rollback: without an interrupted canary it changes nothing" {
  host

  canary rollback

  [ "$status" -eq 0 ]
  [ "$(grep -vc '^flock' "$CALLS" || true)" -eq 0 ]
}

@test "rollback: fails, leaving the new instance, while Caddy will not reload" {
  host
  printf 'W8081=90\nW8082=10\n' >"$CADDY_WEIGHTS" && reload_caddy
  mkdir -p "$(dirname "$CANARY_STATE")" && echo "8081 8082" >"$CANARY_STATE"
  export RELOAD_FAIL="1 2 3"

  canary rollback

  [ "$status" -eq 1 ]
  [ "$(calls 'disable --now')" -eq 0 ]
  [ -e "$CANARY_STATE" ]
}

@test "canary: refuses a version that is not a name or names a port link" {
  host
  for version in ../v2 8082 8081.new; do
    canary "$version"
    [ "$status" -eq 2 ] || { echo "accepted $version"; false; }
  done
  [ ! -s "$CALLS" ]
}

# --- canary.sh: last hardening ---

@test "canary: a failed reload counts as done when Caddy already runs the weights" {
  host
  # The shift never reaches Caddy, and every rollback reload fails, but Caddy never left 100/0.
  export RELOAD_NOOP="1 2 3" RELOAD_FAIL="4 5 6"

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK"' <<<"$(tail -1 <<<"$output")"
  [ "$(calls '^systemctl disable --now sereno-api@8082.service$')" -eq 1 ]
}

@test "canary: rollback_seconds is 0 when the shift never reached Caddy" {
  host
  export RELOAD_NOOP="1 2 3" REAL_SLEEP_2=1

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and .rollback_seconds == 0' <<<"$(tail -1 <<<"$output")"
}

@test "canary: no rollback onto an old instance that is not running" {
  host
  export TRAFFIC="$fixtures/access-5xx.log" DOWN_PORT=8081

  canary

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLBACK_FAILED"' <<<"$(tail -1 <<<"$output")"
  [[ "$output" == *"old instance on 8081 is not serving"* ]]
  [ "$(weights)" = "90/10" ]
  [ "$(calls 'disable --now sereno-api@8082')" -eq 0 ]
}

@test "rollback: refuses while the old instance does not answer /readyz" {
  host
  printf 'W8081=90\nW8082=10\n' >"$CADDY_WEIGHTS" && reload_caddy
  mkdir -p "$(dirname "$CANARY_STATE")" && echo "8081 8082" >"$CANARY_STATE"
  export READY_FAIL_PORT=8081

  canary rollback

  [ "$status" -eq 1 ]
  [ "$(weights)" = "90/10" ]
  [ "$(calls 'disable --now')" -eq 0 ]
  [ -e "$CANARY_STATE" ]
}

@test "rollback: run directly, it takes the deploy lock" {
  host
  mkdir -p "$(dirname "$CANARY_STATE")" && echo "8081 8082" >"$CANARY_STATE"
  export LOCKED=1

  run bash "$root/infra/host/canary.sh" rollback

  [ "$status" -eq 5 ]
  [ "$(calls '^flock -n 9')" -eq 1 ]
  [ "$(calls '^(systemctl|curl)')" -eq 0 ]
  [ -e "$CANARY_STATE" ]
}

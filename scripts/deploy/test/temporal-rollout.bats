#!/usr/bin/env bats
# The worker's rollout under Worker Versioning: the jq filters against responses recorded from the Temporal
# CLI and Grafana, and temporal-rollout.sh against a fake temporal (the CLI over a Worker Deployment kept in a
# JSON file), systemctl, aws, curl and sleep placed first on PATH.

bats_require_minimum_version 1.5.0

setup() {
  here="$BATS_TEST_DIRNAME/.."
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  script="$here/temporal-rollout.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export SERENO_ROOT="$BATS_TEST_TMPDIR/opt" SERENO_JQ_DIR="$here/jq"
  export SERENO_DEPLOY_LOCK="$BATS_TEST_TMPDIR/deploy.lock" WORKER_ROLLOUT_STATE="$BATS_TEST_TMPDIR/rollout.state"
  export TEMPORAL_ADDRESS="https://us-east-1.aws.api.temporal.io:7233" TEMPORAL_NAMESPACE="sereno-prod.a1b2c"
  export TEMPORAL_API_KEY_SECRET_ID="sereno/prod/temporal/api-key"
  export GRAFANA_URL="https://example.grafana.net" SERENO_ENV=prod GRAFANA_TOKENS_SECRET_ID="sereno/prod/grafana/tokens"
  export CALLS="$BATS_TEST_TMPDIR/calls" UNITS="$BATS_TEST_TMPDIR/units" DEPLOYMENT="$BATS_TEST_TMPDIR/deployment.json"
  export RULES="$fixtures/rules-normal.json"
  mkdir -p "$fakes" "$SERENO_ROOT/worker" "$UNITS"
  : >"$CALLS"

  # The Worker Deployment: v1 is current on slot a; v2 is installed on slot b and polls.
  deployment '{current: "v1", ramping: "", versions: {v1: "current", v2: "inactive"}}'
  slot a v1 enabled
  slot b v2 enabled

  # temporal worker deployment … -o json, as CLI 1.10 answers (fixtures/version-*.json), over $DEPLOYMENT.
  # FAIL_<SUBCOMMAND> (dashes as underscores) makes that subcommand fail; FAIL_AFTER_<SUBCOMMAND> applies it,
  # then fails (a lost answer); FAIL_unramp fails only the removal of a ramp. task-queue describe
  # --legacy-mode lists a poller of each version, last seen at 2000 (STALE_POLLERS: 500), after the slots'
  # start at 1000. workflow count answers the next of $WORKFLOW_COUNTS (one JSON object per line; the CLI
  # leaves the count out when it is 0). Logs each call with the address and whether an API key came in the
  # environment.
  cat >"$fakes/temporal" <<'EOF'
#!/usr/bin/env bash
arg() { local name="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$name" ] && { echo "$2"; return; }; shift; done; }
printf 'temporal %s [address=%s key=%s]\n' "$*" "${TEMPORAL_ADDRESS:-}" "$([ "${TEMPORAL_API_KEY:-}" = head.payload.signature ] && echo set)" >>"$CALLS"
if [ "$1 $2" = "workflow count" ]; then
  [ -z "${FAIL_count:-}" ] || { echo "Error: count failed" >&2; exit 1; }
  n=$(($(cat "$DEPLOYMENT.counted" 2>/dev/null || echo 0) + 1)) && echo "$n" >"$DEPLOYMENT.counted"
  line="$(sed -n "${n}p" <<<"${WORKFLOW_COUNTS:-}")"
  echo "${line:-{\}}"
  exit 0
fi
if [ "$1 $2" = "task-queue describe" ]; then
  [[ " $* " == *" --legacy-mode "* ]] || exit 1
  jq --argjson seen "$([ -n "${STALE_POLLERS:-}" ] && echo 500 || echo 2000)" '{pollers: [.versions | keys[] |
    {partition: 0, last_access_time: {seconds: $seen}, identity: "1234@host", deployment_options: {deployment_name: "sereno-worker", build_id: .}}]}' "$DEPLOYMENT"
  exit 0
fi
[ "$1 $2" = "worker deployment" ] || exit 1
sub="$3"
fail="FAIL_${sub//-/_}" fail_after="FAIL_AFTER_${sub//-/_}"
[ -z "${!fail:-}" ] || { echo "Error: $sub failed" >&2; exit 1; }
build="$(arg --build-id "$@")" pct="$(arg --percentage "$@")"
update() { jq "$1" --arg build "$build" --argjson pct "${pct:-0}" "$DEPLOYMENT" >"$DEPLOYMENT.new" && mv "$DEPLOYMENT.new" "$DEPLOYMENT"; }
case "$sub" in
  describe)
    # The deployment exists once a version of it has polled.
    jq -e '.versions != {}' "$DEPLOYMENT" >/dev/null ||
      { echo "Error: error describing worker deployment: no Worker Deployment found with name 'sereno-worker'; does your Worker Deployment have pollers?" >&2; exit 1; }
    jq '{name: "sereno-worker", routingConfig: {currentVersionBuildID: .current, rampingVersionBuildID: .ramping, rampingVersionPercentage: (.pct // 0)},
         versionSummaries: [.versions | to_entries[] | {BuildID: .key, drainageStatus: .value}]}' "$DEPLOYMENT" ;;
  describe-version)
    # A worker of .registers polls from the second look on.
    if [ "$(jq -r '.registers // ""' "$DEPLOYMENT")" = "$build" ] && [ -e "$DEPLOYMENT.looked" ]; then
      update '.versions[$build] = "inactive" | del(.registers)'
    fi
    touch "$DEPLOYMENT.looked"
    jq -e --arg build "$build" '.versions[$build] // empty' "$DEPLOYMENT" >/dev/null ||
      { echo "Error: error describing worker deployment version: Worker Deployment Version not found" >&2; exit 1; }
    jq --arg build "$build" '{deploymentName: "sereno-worker", BuildID: $build, status: .versions[$build],
         taskQueuesInfos: [{name: "smoke", type: "workflow"}]}' "$DEPLOYMENT" ;;
  set-ramping-version)
    if [[ " $* " == *" --delete "* ]] && [ -n "$build" ]; then
      # As CLI 1.10 does: with a Build ID, --delete only sets the ramp to 0 %.
      update '.pct = 0'
    elif [[ " $* " == *" --delete "* ]]; then
      [ -z "${FAIL_unramp:-}" ] || exit 1
      update '.versions[.ramping] = "draining" | .ramping = "" | .pct = 0'
    else
      update '.ramping = $build | .pct = $pct | .versions[$build] = "ramping"'
    fi ;;
  set-current-version)
    update '.versions[.current] = "draining" | .current = $build | .versions[$build] = "current" | if .ramping == $build then .ramping = "" | .pct = 0 else . end' ;;
  *) exit 1 ;;
esac
[ -z "${!fail_after:-}" ] || { echo "Error: $sub: context deadline exceeded" >&2; exit 1; }
EOF
  # systemctl over $UNITS/<unit>.{enabled,active}; STOPS_DURING_RAMP stops sereno-worker@b once ramping.
  cat >"$fakes/systemctl" <<'EOF'
#!/usr/bin/env bash
echo "systemctl $*" >>"$CALLS"
quiet=
[ "$1" != --quiet ] || { quiet=1; shift; }
case "$1" in
  is-active) [ -e "$UNITS/$2.active" ] ;;
  is-enabled) [ -e "$UNITS/$2.enabled" ] ;;
  show) [ "$*" = "show --timestamp=unix -p ActiveEnterTimestamp --value $6" ] && echo @1000 ;;
  disable) [ "$2" = --now ] && rm -f "$UNITS/$3.enabled" "$UNITS/$3.active" ;;
  *) exit 1 ;;
esac
EOF
  cat >"$fakes/aws" <<'EOF'
#!/usr/bin/env bash
echo "aws $*" >>"$CALLS"
case "$*" in
  "secretsmanager get-secret-value --secret-id sereno/prod/temporal/api-key --query SecretString --output text")
    echo "${API_KEY_SECRET:-{\"key_id\":\"k1\",\"token\":\"head.payload.signature\",\"expires_at\":\"2027-01-26T00:00:00Z\"\}}" ;;
  "secretsmanager get-secret-value --secret-id sereno/prod/grafana/tokens --query SecretString --output text")
    echo '{"alerting_read_token": "glsa_readtoken0123456789abcdef"}' ;;
  *) exit 1 ;;
esac
EOF
  # Grafana's rules: $RULES, or $RULES_DURING_RAMP once a version ramps. The token must come on stdin.
  cat >"$fakes/curl" <<'EOF'
#!/usr/bin/env bash
echo "curl $*" >>"$CALLS"
grep -q 'Authorization: Bearer glsa_readtoken0123456789abcdef' || exit 22
if [ -n "${RULES_DURING_RAMP:-}" ] && [ -n "$(jq -r .ramping "$DEPLOYMENT")" ]; then cat "$RULES_DURING_RAMP"; else cat "$RULES"; fi
EOF
  # LOCKED plays another deploy holding the lock.
  cat >"$fakes/flock" <<'EOF'
#!/usr/bin/env bash
echo "flock $*" >>"$CALLS"
[ -z "${LOCKED:-}" ]
EOF
  # Waits nothing; a worker that dies during the ramp dies at the first minute.
  cat >"$fakes/sleep" <<'EOF'
#!/usr/bin/env bash
echo "sleep $*" >>"$CALLS"
if [ -n "${STOPS_DURING_RAMP:-}" ] && [ -n "$(jq -r .ramping "$DEPLOYMENT")" ]; then rm -f "$UNITS/sereno-worker@b.service.active"; fi
EOF
  chmod +x "$fakes"/*
  PATH="$fakes:$PATH"
}

deployment() { jq -n "$1" >"$DEPLOYMENT"; }
routing() { jq -c '{current, ramping}' "$DEPLOYMENT"; }

# slot <a|b> <version> [enabled]: links the slot to an installed version; enabled also starts its worker.
slot() {
  mkdir -p "$SERENO_ROOT/worker/$2"
  ln -sfn "$2" "$SERENO_ROOT/worker/$1"
  if [ "${3:-}" = enabled ]; then
    touch "$UNITS/sereno-worker@$1.service.enabled" "$UNITS/sereno-worker@$1.service.active"
  fi
}

minutes() { grep -c '^sleep 60$' "$CALLS"; }

@test "slot is busy while previous version is DRAINING" {
  run jq -e -f "$SERENO_JQ_DIR/slot-free.jq" "$fixtures/version-draining.json"
  [ "$status" -eq 1 ]
}

@test "slot is free when previous version is DRAINED or has no pollers" {
  run jq -e -f "$SERENO_JQ_DIR/slot-free.jq" "$fixtures/version-drained.json"
  [ "$status" -eq 0 ]
  run jq -e -f "$SERENO_JQ_DIR/slot-free.jq" "$fixtures/version-inactive.json"
  [ "$status" -eq 0 ]
  run jq -e --argjson polling false -f "$SERENO_JQ_DIR/slot-free.jq" "$fixtures/version-draining.json"
  [ "$status" -eq 0 ]
}

@test "slot is never free while its version is current or ramping, polled or not" {
  for version in current ramping; do
    for polling in true false; do
      run jq -e --argjson polling "$polling" -f "$SERENO_JQ_DIR/slot-free.jq" "$fixtures/version-$version.json"
      [ "$status" -eq 1 ]
    done
  done
}

@test "version healthy: normal rules and no data pass" {
  for rules in rules-normal rules-nodata; do
    run jq -e --arg env staging --arg build v2 -f "$SERENO_JQ_DIR/version-healthy.jq" "$fixtures/$rules.json"
    [ "$status" -eq 0 ]
  done
}

@test "version healthy: only the build's own alert counts" {
  run --separate-stderr jq -e --arg env prod --arg build v1 -f "$SERENO_JQ_DIR/version-healthy.jq" "$fixtures/rules-worker-v1-firing.json"
  [ "$status" -eq 1 ]
  [ "$stderr" = "worker-activity-failure-rate: build v1 is Alerting (A=0.31, B=1)" ]
  run jq -e --arg env prod --arg build v2 -f "$SERENO_JQ_DIR/version-healthy.jq" "$fixtures/rules-worker-v1-firing.json"
  [ "$status" -eq 0 ]
  # The rule's other environment has no alert at all.
  run jq -e --arg env staging --arg build v1 -f "$SERENO_JQ_DIR/version-healthy.jq" "$fixtures/rules-worker-v1-firing.json"
  [ "$status" -eq 0 ]
}

@test "version healthy: a missing, paused or failing rule fails closed" {
  rule='.data.groups[].rules[] | select(.name == "worker-activity-failure-rate" and .labels.sereno_env == "prod")'
  for change in "del($rule)" "($rule).isPaused = true" "($rule).health = \"error\"" '.status = "error"'; do
    jq "$change" "$fixtures/rules-normal.json" >"$BATS_TEST_TMPDIR/rules.json"
    run jq -e --arg env prod --arg build v2 -f "$SERENO_JQ_DIR/version-healthy.jq" "$BATS_TEST_TMPDIR/rules.json"
    [ "$status" -eq 1 ]
  done
}

@test "rollout: waits for the version, ramps it to 10 %, watches it 10 minutes and makes it current" {
  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED" and .build_id == "v2" and .slot == "b" and (.verdicts | length) == 10 and all(.verdicts[]; .healthy)' <<<"$output"
  [ "$(routing)" = '{"current":"v2","ramping":""}' ]
  grep -q '^temporal worker deployment describe-version --deployment-name sereno-worker --build-id v2 -o json' "$CALLS"
  grep -q '^temporal worker deployment set-ramping-version --deployment-name sereno-worker --build-id v2 --percentage 10 -y' "$CALLS"
  grep -q '^temporal worker deployment set-current-version --deployment-name sereno-worker --build-id v2 -y' "$CALLS"
  [ "$(minutes)" -eq 10 ]
  # The ramp comes before the watch, and the watch before the switch.
  [ "$(grep -n -e set-ramping -e '^sleep 60$' -e set-current "$CALLS" | sed -n '1p;$p' | cut -d' ' -f4)" = "$(printf 'set-ramping-version\nset-current-version')" ]
  [ ! -e "$WORKER_ROLLOUT_STATE" ]
  # The old version's worker keeps serving its pinned workflows.
  [ -e "$UNITS/sereno-worker@a.service.active" ]
}

@test "rollout: the CLI gets the namespace's address without its scheme and the worker's key only in its environment" {
  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  [ -z "$(grep '^temporal' "$CALLS" | grep -v '\[address=us-east-1.aws.api.temporal.io:7233 key=set\]$')" ]
  run ! grep -q head.payload.signature "$CALLS"
  run ! grep -q glsa_readtoken "$CALLS"
}

@test "rollout: a secret without the key's token stops before anything ramps" {
  for secret in '{"token":""}' '{"key_id":"k1"}' 'head.payload.signature'; do
    API_KEY_SECRET="$secret" run --separate-stderr "$script" v2 b

    [ "$status" -eq 1 ]
    [[ "$stderr" == *"the Temporal API key secret holds no token"* ]]
    [[ "$stderr" != *payload* ]]
  done
  run ! grep -q '^temporal' "$CALLS"
}

@test "rollout: an alert for the new build stops its ramp and its slot" {
  export RULES_DURING_RAMP="$BATS_TEST_TMPDIR/rules.json"
  jq '(.data.groups[].rules[].alerts[]?.labels | select(.service_version == "v1")).service_version = "v2"' \
    "$fixtures/rules-worker-v1-firing.json" >"$RULES_DURING_RAMP"
  # Visibility is eventually consistent: the second look, after a pause, sees them.
  export WORKFLOW_COUNTS=$'{}\n{"count": "2"}'

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and (.verdicts | length) == 1 and .verdicts[0].healthy == false' <<<"$output"
  # The workflows that started on v2 during its ramp, left without a worker.
  jq -e '.stranded == 2' <<<"$output"
  [ "$(grep -cF "workflow count --query TemporalWorkerDeploymentVersion = 'sereno-worker:v2' AND ExecutionStatus = 'Running'" "$CALLS")" -eq 2 ]
  jq -e '.verdicts[0].reason | test("build v2 is Alerting")' <<<"$output"
  [ "$(routing)" = '{"current":"v1","ramping":""}' ]
  grep -q '^temporal worker deployment set-ramping-version --deployment-name sereno-worker --delete -y' "$CALLS"
  grep -qx 'systemctl disable --now sereno-worker@b.service' "$CALLS"
  run ! grep -q set-current-version "$CALLS"
  [ ! -e "$WORKER_ROLLOUT_STATE" ]
}

@test "rollout: an alert for the old build does not stop the new one" {
  export RULES_DURING_RAMP="$fixtures/rules-worker-v1-firing.json"

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED"' <<<"$output"
}

@test "rollout: a worker that stops during the ramp is rolled back" {
  export STOPS_DURING_RAMP=1

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and (.verdicts[0].reason | test("sereno-worker@b is not running")) and .stranded == 0' <<<"$output"
  [ "$(routing)" = '{"current":"v1","ramping":""}' ]
}

@test "rollout: a ramp that cannot be removed is ROLLBACK_FAILED and leaves the worker running" {
  export RULES_DURING_RAMP="$BATS_TEST_TMPDIR/rules.json"
  jq '(.data.groups[].rules[].alerts[]?.labels | select(.service_version == "v1")).service_version = "v2"' \
    "$fixtures/rules-worker-v1-firing.json" >"$RULES_DURING_RAMP"
  # Deleting the ramp fails; ramping it worked.
  export FAIL_unramp=1

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLBACK_FAILED"' <<<"$output"
  [ "$(routing)" = '{"current":"v1","ramping":"v2"}' ]
  [ -e "$UNITS/sereno-worker@b.service.active" ]
  # Kept, so sereno-worker-rollout rollback can finish it.
  [ "$(cat "$WORKER_ROLLOUT_STATE")" = "v2 b" ]
}

@test "rollout: a version that never registers is stopped without traffic" {
  deployment '{current: "v1", ramping: "", versions: {v1: "current"}}'

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  # Nothing ramped, so nothing can be stranded.
  jq -e '.status == "ROLLED_BACK" and (.reason | test("did not register")) and .stranded == 0' <<<"$output"
  run ! grep -q set-ramping-version "$CALLS"
  grep -qx 'systemctl disable --now sereno-worker@b.service' "$CALLS"
}

@test "rollout: the first version becomes current at once, having nothing to ramp from" {
  # No deployment exists until its first version's worker polls.
  deployment '{current: "", ramping: "", versions: {}, registers: "v2"}'

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED" and .first_version == true' <<<"$output"
  [ "$(routing)" = '{"current":"v2","ramping":""}' ]
  run ! grep -q set-ramping-version "$CALLS"
}

@test "rollout: refuses a slot that does not run the build, a rollout left behind, a busy lock or bad arguments" {
  run "$script" v3 b
  [ "$status" -eq 1 ]
  rm "$UNITS/sereno-worker@b.service.active"
  run "$script" v2 b
  [ "$status" -eq 1 ]
  touch "$UNITS/sereno-worker@b.service.active"
  echo "v9 a" >"$WORKER_ROLLOUT_STATE"
  run "$script" v2 b
  [ "$status" -eq 1 ]
  rm "$WORKER_ROLLOUT_STATE"
  LOCKED=1 run "$script" v2 b
  [ "$status" -eq 5 ]
  for args in "v2" "v2 c" "../v2 b" "a b" "v2 b extra"; do
    run "$script" $args
    [ "$status" -eq 2 ]
  done
  run ! grep -q set- "$CALLS"
}

@test "rollback: finishes a rollout that was killed mid-ramp" {
  deployment '{current: "v1", ramping: "v2", pct: 10, versions: {v1: "current", v2: "ramping"}}'
  echo "v2 b" >"$WORKER_ROLLOUT_STATE"

  run --separate-stderr "$script" rollback

  [ "$status" -eq 0 ]
  jq -e '.status == "ROLLED_BACK" and .build_id == "v2" and .slot == "b" and .finished_by == "rollback" and .stranded == 0' <<<"$output"
  [ "$(routing)" = '{"current":"v1","ramping":""}' ]
  grep -qx 'systemctl disable --now sereno-worker@b.service' "$CALLS"
  [ ! -e "$WORKER_ROLLOUT_STATE" ]
}

@test "rollback: a rollout killed after its switch is left promoted" {
  deployment '{current: "v2", ramping: "", versions: {v1: "draining", v2: "current"}}'
  echo "v2 b" >"$WORKER_ROLLOUT_STATE"

  run --separate-stderr "$script" rollback

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED" and .finished_by == "rollback"' <<<"$output"
  [ "$(routing)" = '{"current":"v2","ramping":""}' ]
  run ! grep -q 'systemctl disable' "$CALLS"
  [ ! -e "$WORKER_ROLLOUT_STATE" ]
}

@test "rollback: nothing to do without a rollout left behind" {
  run --separate-stderr "$script" rollback

  [ "$status" -eq 0 ] && [ -z "$output" ]
  run ! grep -q '^temporal' "$CALLS"
}

@test "free slot: the one whose version drained, never the current one" {
  deployment '{current: "v2", ramping: "", versions: {v1: "drained", v2: "current"}}'
  slot a v1 enabled
  run --separate-stderr "$script" free-slot
  [ "$status" -eq 0 ] && [ "$output" = a ]

  deployment '{current: "v1", ramping: "", versions: {v1: "current", v2: "draining"}}'
  run --separate-stderr "$script" free-slot
  [ "$status" -eq 1 ]
  [[ "$stderr" == *"b holds v2, which is draining"* ]]

  # A draining version whose worker was stopped (a rolled-back ramp) polls no more: its slot is free.
  rm "$UNITS/sereno-worker@b.service.enabled" "$UNITS/sereno-worker@b.service.active"
  run --separate-stderr "$script" free-slot
  [ "$status" -eq 0 ] && [ "$output" = b ]
}

@test "free slot: before the first deploy there is no deployment, and slot a is free" {
  rm "$SERENO_ROOT/worker/a" "$SERENO_ROOT/worker/b"
  deployment '{current: "", ramping: "", versions: {}}'

  run --separate-stderr "$script" free-slot

  [ "$status" -eq 0 ] && [ "$output" = a ]
}

@test "free slot: a slot never used is free" {
  rm "$SERENO_ROOT/worker/b"
  deployment '{current: "v1", ramping: "", versions: {v1: "current"}}'

  run --separate-stderr "$script" free-slot

  [ "$status" -eq 0 ] && [ "$output" = b ]
}

@test "retire: stops only slots whose version drained" {
  deployment '{current: "v2", ramping: "", versions: {v1: "drained", v2: "current"}}'
  run --separate-stderr "$script" retire
  [ "$status" -eq 0 ]
  grep -qx 'systemctl disable --now sereno-worker@a.service' "$CALLS"
  run ! grep -q 'disable --now sereno-worker@b' "$CALLS"

  : >"$CALLS"
  slot a v1 enabled
  deployment '{current: "v2", ramping: "", versions: {v1: "draining", v2: "current"}}'
  run --separate-stderr "$script" retire
  [ "$status" -eq 0 ]
  run ! grep -q 'systemctl disable' "$CALLS"
}

@test "rollout: a switch the server applied though the CLI failed is promoted, and its slot keeps running" {
  export FAIL_AFTER_set_current_version=1

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  jq -e '.status == "PROMOTED"' <<<"$output"
  [ "$(routing)" = '{"current":"v2","ramping":""}' ]
  [ -e "$UNITS/sereno-worker@b.service.active" ]
  run ! grep -q 'systemctl disable' "$CALLS"
  [ ! -e "$WORKER_ROLLOUT_STATE" ]
}

@test "rollout: stranded workflows that cannot be counted are null, never left out" {
  export RULES_DURING_RAMP="$BATS_TEST_TMPDIR/rules.json" FAIL_count=1
  jq '(.data.groups[].rules[].alerts[]?.labels | select(.service_version == "v1")).service_version = "v2"' \
    "$fixtures/rules-worker-v1-firing.json" >"$RULES_DURING_RAMP"

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and has("stranded") and .stranded == null' <<<"$output"
}

@test "rollout: a redeployed build waits for its restarted worker to poll, and never ramps without it" {
  # v2 registered before; its worker restarted at 1000 and has not polled since.
  export STALE_POLLERS=1

  run --separate-stderr "$script" v2 b

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and (.reason | test("does not poll")) and .stranded == 0' <<<"$output"
  run ! grep -q set-ramping-version "$CALLS"
  grep -q '^temporal task-queue describe --task-queue smoke --legacy-mode --partitions-legacy 4 -o json' "$CALLS"
}

@test "rollout: every Temporal call has a time limit" {
  run --separate-stderr "$script" v2 b

  [ "$status" -eq 0 ]
  [ -z "$(grep '^temporal' "$CALLS" | grep -v -- '--command-timeout 30s')" ]
}

@test "free slot: a version that cannot be read is no free slot" {
  deployment '{current: "v1", ramping: "", versions: {v1: "current", v2: "draining"}}'
  rm "$UNITS/sereno-worker@b.service.enabled" "$UNITS/sereno-worker@b.service.active"
  export FAIL_describe_version=1

  run --separate-stderr "$script" free-slot

  [ "$status" -eq 1 ]
  [[ "$stderr" == *"b holds v2, which could not be read"* ]]
}

@test "free slot: a version Temporal never saw is free" {
  slot b v7 enabled

  run --separate-stderr "$script" free-slot

  [ "$status" -eq 0 ] && [ "$output" = b ]
}

@test "retire: also stops a slot whose version never took workflows" {
  deployment '{current: "v1", ramping: "", versions: {v1: "current", v2: "inactive"}}'
  run --separate-stderr "$script" retire
  grep -qx 'systemctl disable --now sereno-worker@b.service' "$CALLS"

  : >"$CALLS"
  slot b v7 enabled
  run --separate-stderr "$script" retire
  grep -qx 'systemctl disable --now sereno-worker@b.service' "$CALLS"
  run ! grep -q 'disable --now sereno-worker@a' "$CALLS"
}

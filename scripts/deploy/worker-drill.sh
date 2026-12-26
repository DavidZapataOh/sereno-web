#!/usr/bin/env bash
# Drill of the worker rollout (temporal-rollout.sh, installed on the host as sereno-worker-rollout) against
# `temporal server start-dev` with the smoke worker (infra/smoke/temporal) as the Worker Deployment
# sereno-worker. Each slot is a smoke worker process polling as one Build ID; a stand-in systemctl starts and
# stops them as sereno-deploy and systemd would, and Grafana's rules API is a local file server. The rollout,
# the jq filters, the Temporal CLI and server, and the worker are the real ones.
#   1. v1 on slot a is the first version: it becomes current. A workflow starts there, Pinned, and waits.
#   2. v2 on slot b ramps, and worker-activity-failure-rate fires for v2: the rollout removes the ramp and
#      stops slot b. v1 stays current.
#   3. v3 takes slot b (its version polls no more), ramps, stays healthy and becomes current.
#   4. The waiting workflow is still on v1, a new one runs on v3, and no slot is free: slot a keeps serving
#      the workflow pinned to v1.
#   5. Released, the waiting workflow completes on v1; once v1 drained, retire stops slot a, which is free again.
# Prints each step; exits 0 only when every check passes.
# Needs temporal, jq, curl and python3 on PATH, and the smoke worker built:
#   cargo build --manifest-path infra/smoke/Cargo.toml -p smoke-temporal-worker --bins
# Usage: worker-drill.sh <directory with the smoke worker and start binaries>
set -euo pipefail

[ $# -eq 1 ] && [ -x "$1/worker" ] && [ -x "$1/start" ] || { echo "usage: $(basename "$0") <smoke binaries directory>" >&2; exit 2; }
bin="$(cd "$1" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"
fixtures="$here/test/fixtures"
port="${DRILL_TEMPORAL_PORT:-7244}"

work="$(mktemp -d)"
cleanup() {
  local pid
  for pid in "$work"/*.pid; do
    [ -e "$pid" ] && kill "$(cat "$pid")" 2>/dev/null || true
  done
  # The dev server takes a moment to stop; the next drill reuses its port.
  wait 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
fail() { echo "DRILL FAILED: $*" >&2; exit 1; }

export TEMPORAL_ADDRESS="127.0.0.1:$port" TEMPORAL_NAMESPACE=default TEMPORAL_API_KEY_SECRET_ID=
export SERENO_ROOT="$work/opt" SERENO_JQ_DIR="$here/jq" SERENO_DEPLOY_LOCK="$work/deploy.lock"
export WORKER_ROLLOUT_STATE="$work/rollout.state" SERENO_ROLLOUT_MINUTES=1 SERENO_ENV=prod
export GRAFANA_READ_TOKEN=drill-read-token-0123456789
mkdir -p "$work/bin" "$work/units" "$work/grafana/api/prometheus/grafana/api/v1" "$SERENO_ROOT/worker"
openssl rand -base64 32 >"$work/codec-key"

# systemd's part: a slot's unit is a worker process; enabled is a file, active a live pid, and its start time
# (ActiveEnterTimestamp) the moment deploy started it.
cat >"$work/bin/systemctl" <<'EOF'
#!/usr/bin/env bash
[ "$1" != --quiet ] || shift
unit="${*: -1}" slot="${unit#sereno-worker@}" slot="${slot%.service}"
pid="$DRILL_WORK/slot-$slot.pid"
case "$1" in
  is-active) [ -e "$pid" ] && kill -0 "$(cat "$pid")" 2>/dev/null ;;
  is-enabled) [ -e "$DRILL_WORK/units/$slot.enabled" ] ;;
  show) echo "@$(cat "$DRILL_WORK/slot-$slot.started")" ;;
  disable)
    [ "$2" = --now ] || exit 1
    rm -f "$DRILL_WORK/units/$slot.enabled"
    [ ! -e "$pid" ] || { kill "$(cat "$pid")" 2>/dev/null || true; rm -f "$pid"; } ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$work/bin/systemctl"
# util-linux's flock, which the host has, is missing on macOS.
if ! command -v flock >/dev/null; then
  printf '#!/bin/sh\nexit 0\n' >"$work/bin/flock" && chmod +x "$work/bin/flock"
fi
export DRILL_WORK="$work" PATH="$work/bin:$PATH"

# What sereno-deploy worker <slot> <build> does: link the slot to the build and start its worker.
deploy() {
  local slot="$1" build="$2"
  mkdir -p "$SERENO_ROOT/worker/$build"
  ln -sfn "$build" "$SERENO_ROOT/worker/$slot"
  touch "$work/units/$slot.enabled"
  date +%s >"$work/slot-$slot.started"
  TEMPORAL_ADDRESS="http://$TEMPORAL_ADDRESS" SMOKE_CODEC_KEY_FILE="$work/codec-key" \
    TEMPORAL_DEPLOYMENT_NAME=sereno-worker TEMPORAL_BUILD_ID="$build" \
    "$bin/worker" >"$work/worker-$build.log" 2>&1 &
  echo "$!" >"$work/slot-$slot.pid"
}
rollout() { "$here/temporal-rollout.sh" "$@"; }
start() { TEMPORAL_ADDRESS="http://$TEMPORAL_ADDRESS" SMOKE_CODEC_KEY_FILE="$work/codec-key" "$bin/start" "$@"; }
pinned_to() {
  temporal workflow describe -w "$1" -o json |
    jq -r '[.workflowExecutionInfo.versioningInfo.behavior, .workflowExecutionInfo.versioningInfo.deploymentVersion.buildId] | join(" ")'
}
rules() { cp "$1" "$work/grafana/api/prometheus/grafana/api/v1/rules"; }

step "start-dev on $TEMPORAL_ADDRESS, drainage checked every 5 s"
temporal server start-dev --headless --port "$port" --http-port $((port + 1)) --metrics-port $((port + 2)) \
  --log-level error \
  --dynamic-config-value 'matching.wv.VersionDrainageStatusRefreshInterval="5s"' \
  --dynamic-config-value 'matching.wv.VersionDrainageStatusVisibilityGracePeriod="5s"' \
  >"$work/server.log" 2>&1 &
echo "$!" >"$work/server.pid"
for _ in $(seq 60); do temporal operator cluster health >/dev/null 2>&1 && break; sleep 1; done
temporal operator cluster health >/dev/null || { cat "$work/server.log" >&2; fail "the dev server did not start"; }
python3 -u -m http.server --bind 127.0.0.1 --directory "$work/grafana" 0 >"$work/grafana.log" 2>&1 &
echo "$!" >"$work/grafana.pid"
for _ in $(seq 50); do grep -qo 'port [0-9]*' "$work/grafana.log" && break; sleep 0.1; done
grafana_port="$(grep -o 'port [0-9]*' "$work/grafana.log" | head -n 1 | cut -d' ' -f2)"
export GRAFANA_URL="http://127.0.0.1:$grafana_port"
rules "$fixtures/rules-normal.json"

step "1. v1, the first version, on slot a"
deploy a v1
rollout v1 a | tee "$work/v1.json"
jq -e '.status == "PROMOTED" and .first_version == true' "$work/v1.json" >/dev/null || fail "v1 was not made current"
held="$(start --message held --hold | jq -r .workflow_id)"
for _ in $(seq 20); do [ "$(pinned_to "$held")" = "VERSIONING_BEHAVIOR_PINNED v1" ] && break; sleep 1; done
[ "$(pinned_to "$held")" = "VERSIONING_BEHAVIOR_PINNED v1" ] || fail "$held is not pinned to v1: $(pinned_to "$held")"
echo "$held waits, pinned to v1"

step "2. v2 on slot b fails its watch and is rolled back"
[ "$(rollout free-slot)" = b ] || fail "slot b is not free"
deploy b v2
jq '(.data.groups[].rules[].alerts[]?.labels | select(.service_version == "v1")).service_version = "v2"' \
  "$fixtures/rules-worker-v1-firing.json" >"$work/rules-v2-firing.json"
rules "$work/rules-v2-firing.json"
code=0
rollout v2 b | tee "$work/v2.json" || code=$?
if [ "$code" -ne 1 ] || ! jq -e '.status == "ROLLED_BACK" and .stranded == 0' "$work/v2.json" >/dev/null; then
  fail "v2 was not rolled back"
fi
temporal worker deployment describe --name sereno-worker -o json |
  jq -e '.routingConfig.currentVersionBuildID == "v1" and .routingConfig.rampingVersionBuildID == ""' >/dev/null ||
  fail "v1 is not the only version taking new workflows"
systemctl --quiet is-active sereno-worker@b.service && fail "slot b still runs"
echo "v1 stays current; slot b is stopped"

step "3. v3 takes slot b and becomes current"
rules "$fixtures/rules-normal.json"
[ "$(rollout free-slot)" = b ] || fail "slot b is not free after its version was rolled back"
deploy b v3
rollout v3 b | tee "$work/v3.json"
jq -e '.status == "PROMOTED" and (.verdicts | length) == 1' "$work/v3.json" >/dev/null || fail "v3 was not promoted"

step "4. the pinned workflow stays on v1; a new one runs on v3; no slot is free"
[ "$(pinned_to "$held")" = "VERSIONING_BEHAVIOR_PINNED v1" ] || fail "$held left v1: $(pinned_to "$held")"
fresh="$(start --message fresh | jq -r .workflow_id)"
[ "$(pinned_to "$fresh")" = "VERSIONING_BEHAVIOR_PINNED v3" ] || fail "$fresh did not run on v3: $(pinned_to "$fresh")"
rollout free-slot >/dev/null 2>"$work/free.err" && fail "a slot was free while v1 serves $held"
cat "$work/free.err"

step "5. released, the pinned workflow completes on v1; v1 drains and its slot stops"
temporal workflow signal -w "$held" --name release >/dev/null
temporal workflow result -w "$held" >/dev/null 2>&1 || true
status="$(temporal workflow describe -w "$held" -o json | jq -r .workflowExecutionInfo.status)"
[ "$status" = WORKFLOW_EXECUTION_STATUS_COMPLETED ] || fail "$held ended $status"
echo "$held completed on v1"
for _ in $(seq 60); do
  [ "$(temporal worker deployment describe-version --deployment-name sereno-worker --build-id v1 -o json | jq -r .status)" = drained ] && break
  sleep 2
done
rollout retire
systemctl --quiet is-active sereno-worker@a.service && fail "slot a still runs after v1 drained"
[ "$(rollout free-slot)" = a ] || fail "slot a is not free after v1 drained"

step "the drill passed"

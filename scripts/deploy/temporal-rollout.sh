#!/usr/bin/env bash
# Rolls a worker build out on the host with Temporal's Worker Versioning, installed as sereno-worker-rollout.
# Each worker slot (sereno-worker@a, sereno-worker@b) runs one Build ID of the Worker Deployment sereno-worker;
# new workflows start on the deployment's current version and stay Pinned to it, so a version's slot runs
# until the version drains.
# https://docs.temporal.io/production-deployment/worker-deployments/worker-versioning
#
#   sereno-worker-rollout <build-id> <a|b>   rolls out the build sereno-deploy started on that slot:
#     1. Waits up to 2 minutes for the version to register and for the slot's worker, started by sereno-deploy,
#        to poll every task queue of it (a Build ID deployed again was registered by its earlier worker), then
#        sends it 10 % of new
#        workflows (set-ramping-version). The first version of the deployment becomes current at once: there is
#        no older one to ramp from or roll back to.
#     2. For 10 minutes, every minute: the slot's worker must run and Grafana's worker-activity-failure-rate
#        must not fire for this build (jq/version-healthy.jq; the rule groups by service_version, the build).
#     3. Makes it current (set-current-version). The previous version drains: its slot keeps serving the
#        workflows pinned to it until retire stops it.
#     Any failure removes the ramp and stops the slot (systemctl disable --now): new workflows stay on the
#     current version. A build that became current although the CLI reported a failure (its answer was lost)
#     is promoted, and its slot keeps running. Workflows that started on the build during the ramp stay pinned
#     to it with no worker; the result counts them (stranded: 0 when nothing ramped, null when the count
#     failed) for a person to reset onto the current version (infra/README.md, "Stranded workflows").
#     Prints {"status", "build_id", "slot", "started_at", "finished_at", "verdicts"} (plus first_version,
#     reason or stranded) on stdout. status is PROMOTED, ROLLED_BACK, or ROLLBACK_FAILED when the ramp could
#     not be removed (the slot is left running and the host needs a person). Exits 0 only when promoted; 1
#     otherwise, also when it refuses to start (then it prints no result).
#   sereno-worker-rollout free-slot   prints the slot a new build may take: one never used, or one whose
#     version is neither current nor ramping and is drained, inactive, or draining with its worker stopped
#     (jq/slot-free.jq). Exits 1 naming why when there is none.
#     A version the CLI cannot read, for any reason but not existing, keeps its slot.
#   sereno-worker-rollout retire      stops the slots whose version drained, or never took workflows (inactive,
#     or never registered: a rollout that did not start), so they hold no memory.
#   sereno-worker-rollout rollback    finishes a rollout that was killed. Run Command ends a command at its
#     executionTimeout, or on cancel, with SIGKILL, which no trap catches; the rollout keeps "<build> <slot>"
#     in /var/lib/sereno/worker-rollout.state while its build may ramp, and this removes the ramp and stops
#     the slot, unless the build had become current, and prints the rollout's result as above, with
#     "finished_by": "rollback". Without the file it does nothing and prints nothing.
# Every Temporal call is limited to 30 s (--command-timeout).
#
# The CLI uses the worker's own API key (secret TEMPORAL_API_KEY_SECRET_ID): its namespace Write permission
# allows SetWorkerDeploymentCurrentVersion and SetWorkerDeploymentRampingVersion
# (https://docs.temporal.io/cloud/manage-access/permissions-reference). The key reaches the CLI in its
# environment, never in argv. TEMPORAL_ADDRESS, TEMPORAL_NAMESPACE and TEMPORAL_API_KEY_SECRET_ID come from
# /etc/sereno/env, GRAFANA_URL, SERENO_ENV and GRAFANA_TOKENS_SECRET_ID from /etc/sereno/deploy.env, when unset.
# Holds the deploy lock; exits 5 while another deploy runs and 2 on bad arguments.
set -euo pipefail

usage() { echo "usage: $(basename "$0") <build-id> <a|b> | free-slot | retire | rollback" >&2; exit 2; }

case "$#:${1:-}" in
  1:free-slot | 1:retire | 1:rollback) mode="$1" ;;
  2:*)
    mode=rollout build="$1" slot="$2"
    [[ "$build" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
    [[ "$build" =~ ^(a|b)(\.new)?$ ]] && usage
    [[ "$slot" =~ ^(a|b)$ ]] || usage
    ;;
  *) usage ;;
esac

deployment=sereno-worker
root="${SERENO_ROOT:-/opt/sereno}/worker"
jq_dir="${SERENO_JQ_DIR:-/usr/local/share/sereno/jq}"
state_file="${WORKER_ROLLOUT_STATE:-/var/lib/sereno/worker-rollout.state}"
minutes="${SERENO_ROLLOUT_MINUTES:-10}"
ramp_percentage=10

log() { echo "sereno-worker-rollout: $*" >&2; }
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
# Sleeps with the deploy lock (fd 9) closed, so no child outlives the rollout holding it.
pause() { sleep "$1" 9>&-; }

exec 9>"${SERENO_DEPLOY_LOCK:-/run/sereno-deploy.lock}"
flock -n 9 || { log "another deploy is running"; exit 5; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

env_value() { sed -n "s/^$1=//p" "$2" | tail -n 1; }
for name in TEMPORAL_ADDRESS TEMPORAL_NAMESPACE TEMPORAL_API_KEY_SECRET_ID; do
  [ -n "${!name+set}" ] || printf -v "$name" '%s' "$(env_value "$name" /etc/sereno/env)"
done
if [ -z "${GRAFANA_URL:-}" ]; then
  set -a
  # shellcheck source=/dev/null
  . /etc/sereno/deploy.env
  set +a
fi
# The CLI takes host:port; the workers' address may carry a scheme.
export TEMPORAL_ADDRESS="${TEMPORAL_ADDRESS#*://}" TEMPORAL_NAMESPACE
if [ -n "$TEMPORAL_API_KEY_SECRET_ID" ]; then
  TEMPORAL_API_KEY="$(aws secretsmanager get-secret-value --secret-id "$TEMPORAL_API_KEY_SECRET_ID" --query SecretString --output text |
    jq -er '.token | strings | select(. != "")' 2>/dev/null)" || { log "the Temporal API key secret holds no token"; exit 1; }
  export TEMPORAL_API_KEY
fi

temporal_cli() { temporal "$@" --command-timeout 30s 9>&-; }
cli() { temporal_cli worker deployment "$@"; }
describe() { cli describe --name "$deployment" -o json; }
describe_version() { cli describe-version --deployment-name "$deployment" --build-id "$1" -o json; }
# Prints the version's description; fails with "missing" on stdout when Temporal never saw it, and with
# nothing when it could not be read.
read_version() {
  if describe_version "$1" 2>"$work/version.err"; then return 0; fi
  if grep -q "Worker Deployment Version not found" "$work/version.err"; then echo missing; else cat "$work/version.err" >&2; fi
  return 1
}
# Whether every workflow task queue of the build has a poller of it seen since the slot's worker started.
polls_since_start() {
  local info started queue
  info="$(describe_version "$build" 2>/dev/null)" || return 1
  started="$(systemctl show --timestamp=unix -p ActiveEnterTimestamp --value "$(unit "$slot")")" || return 1
  started="${started#@}"
  [[ "$started" =~ ^[0-9]+$ ]] || return 1
  for queue in $(jq -r '[.taskQueuesInfos[]? | select(.type == "workflow") | .name] | unique | .[]' <<<"$info"); do
    temporal_cli task-queue describe --task-queue "$queue" --legacy-mode --partitions-legacy 4 -o json 2>/dev/null |
      jq -e --arg build "$build" --argjson since "$started" \
        'any(.pollers[]?; .deployment_options.build_id == $build and (.last_access_time.seconds // 0) >= $since)' >/dev/null ||
      return 1
  done
  [ -n "$(jq -r '.taskQueuesInfos[]? | select(.type == "workflow") | .name' <<<"$info")" ]
}
# Sets current and ramping to the deployment's current and ramping Build IDs ("" when none, also before
# the deployment exists: Temporal creates it when its first version polls).
read_routing() {
  local json
  if ! json="$(describe 2>"$work/describe.err")"; then
    if grep -q "no Worker Deployment found" "$work/describe.err"; then
      current="" ramping=""
      return 0
    fi
    cat "$work/describe.err" >&2
    return 1
  fi
  current="$(jq -er '.routingConfig.currentVersionBuildID // ""' <<<"$json")" &&
    ramping="$(jq -er '.routingConfig.rampingVersionBuildID // ""' <<<"$json")"
}
unit() { echo "sereno-worker@$1.service"; }
# The version a slot links to, empty when the slot was never used.
slot_version() {
  [ -L "$root/$1" ] || return 0
  basename "$(readlink "$root/$1")"
}

# Removes the build's ramp, if it ramps, and stops its slot. Returns 2, leaving the slot running, when the build
# is current (a switch whose answer was lost); fails, leaving the slot running, when the ramp stays: new
# workflows would wait on a stopped worker.
roll_back() {
  local attempt
  for attempt in 1 2 3 4; do
    if read_routing; then
      if [ "$current" = "$build" ]; then
        rm -f "$state_file"
        log "$build is current: the switch applied although its answer was lost; $(unit "$slot") keeps running"
        return 2
      fi
      [ "$ramping" = "$build" ] || break
      # With --build-id, CLI 1.10 only sets the ramp to 0 % and leaves the version ramping.
      [ "$attempt" -eq 4 ] ||
        cli set-ramping-version --deployment-name "$deployment" --delete -y >/dev/null ||
        log "removing the ramp of $build failed (attempt $attempt of 3)"
    else
      log "the deployment could not be read"
      ramping="$build"
    fi
    [ "$attempt" -eq 4 ] || pause 2
  done
  if [ "$ramping" = "$build" ]; then
    log "ROLLBACK FAILED: $build may still ramp, so $(unit "$slot") keeps running; remove the ramp (temporal worker deployment set-ramping-version --delete), then run sereno-worker-rollout rollback"
    return 1
  fi
  systemctl disable --now "$(unit "$slot")" || log "$(unit "$slot") did not stop"
  if [ "${ramp_began:-true}" = true ]; then stranded="$(count_running "$build")"; else stranded=0; fi
  rm -f "$state_file"
}

# Running workflows pinned to a build: those a rolled-back build leaves without a worker. Visibility is
# eventually consistent, so it looks twice, 10 s apart, and keeps the larger count; null if either look fails.
count_running() {
  local query="TemporalWorkerDeploymentVersion = '$deployment:$1' AND ExecutionStatus = 'Running'" first second
  first="$(temporal_cli workflow count --query "$query" -o json 2>/dev/null | jq -er '.count // 0')" || { echo null; return; }
  pause 10
  second="$(temporal_cli workflow count --query "$query" -o json 2>/dev/null | jq -er '.count // 0')" || { echo null; return; }
  echo $((first > second ? first : second))
}

# The rollout's result: result <status> [extra JSON object].
result() {
  jq -nc --arg status "$1" --arg build "$build" --arg slot "$slot" --arg started_at "${started_at:-}" \
    --arg finished_at "$(now)" --slurpfile verdicts "$work/verdicts" --argjson extra "${2:-{\}}" \
    '{status: $status, build_id: $build, slot: $slot}
     + (if $started_at == "" then {} else {started_at: $started_at} end)
     + {finished_at: $finished_at, verdicts: $verdicts} + $extra'
}

case "$mode" in
  rollback)
    if [ ! -e "$state_file" ]; then
      log "no interrupted rollout"
      exit 0
    fi
    read -r build slot <"$state_file"
    [[ "$build" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] && [[ "$slot" =~ ^(a|b)$ ]] ||
      { log "$state_file is not a build and a slot"; exit 1; }
    : >"$work/verdicts"
    code=0
    roll_back || code=$?
    case "$code" in
      0)
        log "$build ramps no more; $(unit "$slot") is stopped"
        result ROLLED_BACK "$(jq -nc --argjson stranded "$stranded" '{finished_by: "rollback", stranded: $stranded}')"
        ;;
      2) result PROMOTED '{"finished_by": "rollback"}' ;;
      *) result ROLLBACK_FAILED '{"finished_by": "rollback"}' && exit 1 ;;
    esac
    exit 0
    ;;
  free-slot | retire)
    read_routing || { log "the deployment could not be read"; exit 1; }
    free=
    for s in a b; do
      version="$(slot_version "$s")"
      if [ -z "$version" ]; then
        [ "$mode" = retire ] || { free="$s"; break; }
        continue
      fi
      if [ "$version" = "$current" ] || [ "$version" = "$ramping" ]; then
        log "$s holds $version, which is $([ "$version" = "$current" ] && echo current || echo ramping)"
        continue
      fi
      if info="$(read_version "$version")"; then
        status="$(jq -r '.status // "" | ascii_downcase' <<<"$info")"
      elif [ "$info" = missing ]; then
        # Never registered: nothing ever ran on it.
        status=missing
      else
        log "$s holds $version, which could not be read"
        continue
      fi
      if [ "$mode" = retire ]; then
        if [[ "$status" =~ ^(drained|inactive|missing)$ ]] && systemctl --quiet is-enabled "$(unit "$s")"; then
          systemctl disable --now "$(unit "$s")"
          log "$s held $version, which is $status: stopped"
        fi
        continue
      fi
      [ "$status" != missing ] || { free="$s"; break; }
      polling=true
      systemctl --quiet is-enabled "$(unit "$s")" || polling=false
      if jq -e --argjson polling "$polling" -f "$jq_dir/slot-free.jq" <<<"$info" >/dev/null; then
        free="$s"
        break
      fi
      log "$s holds $version, which is $status$([ "$polling" = true ] && echo " and still serves its pinned workflows")"
    done
    if [ "$mode" = free-slot ]; then
      [ -n "$free" ] || { log "no slot is free"; exit 1; }
      echo "$free"
    fi
    exit 0
    ;;
esac

# rollout
[ "$(slot_version "$slot")" = "$build" ] || { log "slot $slot does not hold $build; sereno-deploy worker $slot installs it"; exit 1; }
systemctl --quiet is-active "$(unit "$slot")" || { log "$(unit "$slot") is not running"; exit 1; }
if [ -e "$state_file" ]; then
  log "not starting: an interrupted rollout left $state_file; run sereno-worker-rollout rollback first"
  exit 1
fi
grafana_auth="${GRAFANA_READ_TOKEN:-}"
if [ -z "$grafana_auth" ]; then
  grafana_auth="$(aws secretsmanager get-secret-value --secret-id "$GRAFANA_TOKENS_SECRET_ID" --query SecretString --output text |
    jq -r '.alerting_read_token // empty')" || true
fi
[[ "$grafana_auth" =~ ^[A-Za-z0-9._~+/=-]{16,}$ ]] || { log "grafana/tokens holds no alerting_read_token"; exit 1; }
grafana_auth="header = \"Authorization: Bearer $grafana_auth\""

started_at="$(now)"
state=idle
: >"$work/verdicts"

# Every exit after the state file was written, a failed check, an error or a catchable signal, rolls back
# unless the build was promoted. SIGKILL is left to sereno-worker-rollout rollback.
reason=
on_exit() {
  local status=$?
  set +e
  if [ "$state" = started ]; then
    local code=0
    roll_back || code=$?
    case "$code" in
      0)
        result ROLLED_BACK "$(jq -nc --arg reason "$reason" --argjson stranded "$stranded" '{reason: $reason, stranded: $stranded}')"
        status=1
        ;;
      2)
        result PROMOTED "$(jq -nc --arg reason "$reason" '{after_error: $reason}')"
        status=0
        ;;
      *)
        result ROLLBACK_FAILED "$(jq -nc --arg reason "$reason" '{reason: $reason}')"
        status=1
        ;;
    esac
  fi
  rm -rf "$work"
  exit "$status"
}
trap on_exit EXIT

# Written before the build can get any workflow, removed once it gets none or is current.
mkdir -p "$(dirname "$state_file")"
echo "$build $slot" >"$state_file"
state=started

ramp_began=false
deadline=$((SECONDS + 120))
for attempt in $(seq 24); do
  polls_since_start && break
  if [ "$attempt" -eq 24 ] || [ "$SECONDS" -ge "$deadline" ]; then
    reason="$build did not register within 2 minutes, or the worker sereno-deploy started does not poll"
    log "$reason"
    exit 1
  fi
  pause 5
done

read_routing || { reason="the deployment could not be read"; exit 1; }
if [ "$current" = "$build" ]; then
  state=promoted
  rm -f "$state_file"
  result PROMOTED '{"already_current": true}'
  exit 0
fi

switch() {
  local attempt
  for attempt in 1 2 3; do
    cli "$@" -y >/dev/null && return 0
    log "$1 $build failed (attempt $attempt of 3)"
    [ "$attempt" -eq 3 ] || pause 5
  done
  return 1
}

if [ -z "$current" ]; then
  switch set-current-version --deployment-name "$deployment" --build-id "$build" ||
    { reason="$build could not become current"; exit 1; }
  state=promoted
  rm -f "$state_file"
  result PROMOTED '{"first_version": true}'
  exit 0
fi

# Rejected while the version's worker does not poll every task queue the deployment has seen. Its answer may
# be lost after the ramp applied, so the rollback counts stranded workflows from here on.
ramp_began=true
switch set-ramping-version --deployment-name "$deployment" --build-id "$build" --percentage "$ramp_percentage" ||
  { reason="$build could not ramp"; exit 1; }
log "$build ramps at $ramp_percentage %"

for minute in $(seq "$minutes"); do
  pause 60
  entry="$(jq -nc --argjson minute "$minute" --arg at "$(now)" '{minute: $minute, at: $at}')"
  if ! systemctl --quiet is-active "$(unit "$slot")"; then
    reason="sereno-worker@$slot is not running"
  elif ! rules="$(printf '%s\n' "$grafana_auth" | curl -fsS --max-time 10 --retry 2 --retry-all-errors -K - "$GRAFANA_URL/api/prometheus/grafana/api/v1/rules")"; then
    reason="Grafana's rules could not be read"
  elif ! reason="$(jq -e --arg env "$SERENO_ENV" --arg build "$build" -f "$jq_dir/version-healthy.jq" <<<"$rules" 2>&1 >/dev/null)"; then
    reason="${reason%$'\n'}"
    reason="${reason//$'\n'/; }"
  else
    reason=
  fi
  if [ -n "$reason" ]; then
    jq -c --arg reason "$reason" '. + {healthy: false, reason: $reason}' <<<"$entry" >>"$work/verdicts"
    log "minute $minute: $reason"
    exit 1
  fi
  jq -c '. + {healthy: true}' <<<"$entry" >>"$work/verdicts"
done

switch set-current-version --deployment-name "$deployment" --build-id "$build" ||
  { reason="$build could not become current"; exit 1; }
state=promoted
rm -f "$state_file"
log "$build is current; the previous version drains on its slot until retire stops it"
result PROMOTED

#!/usr/bin/env bash
# sereno-canary <version>: moves the API's traffic to an installed release through a canary on the idle port.
#   1. Refuses, changing nothing, while an interrupted canary is left (see rollback below), unless the
#      Collector runs (otherwise the rules see no data) and the Grafana gate passes, and unless Caddy's live
#      config and /etc/caddy/weights.env agree on which port is idle.
#   2. Points /opt/sereno/api/<idle port> at the release, starts sereno-api@<idle port> and waits up to
#      120 s for its /readyz.
#   3. Weights 90/10 for 10 minutes, then 0/100 for 15. Each is written to weights.env, applied with
#      `systemctl reload caddy`, a graceful config change that keeps open connections
#      (https://caddyserver.com/docs/command-line#caddy-reload), and read back from Caddy's live config.
#      Every minute the new instance must be active and answer /readyz (one failed minute is tolerated), and
#      the gate must pass; from a phase's third minute canary-verdict.jq judges the phase's traffic in the
#      access log. A 5xx Caddy logs without an upstream (no instance could take the request) counts against
#      the new release. Any failure rolls back at once: the old instance, still running, takes all traffic
#      and the new one stops. The full phase also rolls back when it ends with too little traffic to judge
#      while the canary phase had enough.
#   4. Stops the old instance.
# Prints {"status", "started_at", "finished_at", "rollback_seconds", "verdicts"} on stdout. status is PROMOTED,
# ROLLED_BACK or ROLLBACK_FAILED (the old instance was not serving or Caddy would not take traffic back: the
# new instance is left running and the host needs a person). rollback_seconds runs from the moment Caddy's
# live config first showed the new release's weight to the moment it shows none (0 if it never had any).
# Exits 0 only when promoted; 1 otherwise, also when it refuses to start (then it prints no result).
# The gate (grafana-alerts-ok.jq) needs unverified-figures and api-down Normal in this environment; Grafana
# unreachable counts as failing. Its read token comes from grafana/tokens (alerting_read_token) and reaches
# curl on stdin, never in argv.
#
# sereno-canary rollback: finishes an interrupted canary. SSM Run Command ends a command at its
# executionTimeout, or on cancel, with SIGKILL to the whole process group (amazon-ssm-agent,
# agent/executers/executers_unix.go, killProcess), which no trap can catch. So the canary keeps its ports in
# /var/lib/sereno/canary.state while the new instance may hold traffic, and this mode, run by the pipeline
# when the canary gave no result, puts all traffic back on the old instance, checks it in Caddy's live config
# and stops the new one. Without the file it does nothing. The canary needs up to 27 minutes plus 2 for
# readiness, and each minute's checks can add up to about 30 s (Grafana and /readyz retries): give its Run
# Command an executionTimeout of at least 45 minutes.
set -euo pipefail

usage() { echo "usage: $(basename "$0") <version> | rollback" >&2; exit 2; }
[ $# -eq 1 ] || usage
version="$1"
if [ "$version" != rollback ]; then
  [[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
  # Port links share the directory with the versions.
  [[ "$version" =~ ^(8081|8082)(\.new)?$ ]] && usage
fi

if [ -z "${GRAFANA_URL:-}" ]; then
  set -a
  # shellcheck source=/dev/null
  . /etc/sereno/deploy.env
  set +a
fi
root="${SERENO_ROOT:-/opt/sereno}/api"
weights_file="${CADDY_WEIGHTS:-/etc/caddy/weights.env}"
access_log="${CADDY_ACCESS_LOG:-/var/log/caddy/access.log}"
admin_socket="${CADDY_ADMIN_SOCKET:-/run/caddy/admin.sock}"
jq_dir="${SERENO_JQ_DIR:-/usr/local/share/sereno/jq}"
state_file="${CANARY_STATE:-/var/lib/sereno/canary.state}"
gate_rules='["unverified-figures","api-down"]'
min_requests=20

log() { echo "sereno-canary: $*" >&2; }
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
# Sleeps with the deploy lock (fd 9) closed, so no child outlives the canary holding it.
pause() { sleep "$1" 9>&-; }

# The API's weights Caddy runs, read from its live config.
live_weights() {
  curl -fsS --max-time 10 --unix-socket "$admin_socket" http://localhost/config/ |
    jq -c -L "$jq_dir" 'include "api-weights"; api_weights'
}

# set_weights <weight of the old port> <weight of the new port>: writes weights.env in one rename, reloads
# Caddy and fails unless Caddy's live config then runs those weights; three attempts, two seconds apart. A
# failed reload is harmless when Caddy already runs them.
set_weights() {
  local w8081="$1" w8082="$2" attempt
  if [ "$new" = 8081 ]; then w8081="$2" w8082="$1"; fi
  printf 'W8081=%s\nW8082=%s\n' "$w8081" "$w8082" >"$weights_file.new"
  mv "$weights_file.new" "$weights_file"
  for attempt in 1 2 3; do
    systemctl reload caddy.service || log "caddy reload failed (attempt $attempt of 3)"
    if [ "$(live_weights)" = "{\"8081\":$w8081,\"8082\":$w8082}" ]; then
      return 0
    fi
    log "Caddy does not run W8081=$w8081 W8082=$w8082 (attempt $attempt of 3)"
    [ "$attempt" -eq 3 ] || pause 2
  done
  return 1
}

# Takes all traffic back to the old instance and stops the new one. Fails, leaving the new one running and its
# traffic where it is, when the old instance is not serving or Caddy's live config still sends the new one
# traffic.
roll_back() {
  if ! systemctl is-active --quiet "sereno-api@$old.service" ||
    ! curl -fs -o /dev/null --max-time 5 --retry 2 --retry-delay 1 --retry-all-errors "http://127.0.0.1:$old/readyz"; then
    log "ROLLBACK FAILED: the old instance on $old is not serving, so traffic stays where it is and sereno-api@$new keeps running; start sereno-api@$old, then run sereno-deploy rollback api"
    return 1
  fi
  if ! set_weights 100 0; then
    log "ROLLBACK FAILED: Caddy still sends traffic to $new, so sereno-api@$new keeps running; repair Caddy, then run sereno-deploy rollback api"
    return 1
  fi
  if [ -n "${shifted_at:-}" ]; then rollback_seconds=$(($(date +%s) - shifted_at)); else rollback_seconds=0; fi
  systemctl disable --now "sereno-api@$new.service" || log "sereno-api@$new.service did not stop"
  rm -f "$state_file"
}

if [ "$version" = rollback ]; then
  # Run by sereno-deploy, fd 9 already holds the deploy lock; run directly, take it.
  if ! { true >&9; } 2>/dev/null; then
    exec 9>"${SERENO_DEPLOY_LOCK:-/run/sereno-deploy.lock}"
  fi
  flock -n 9 || { log "another deploy is running"; exit 5; }
  if [ ! -e "$state_file" ]; then
    log "no interrupted canary"
    exit 0
  fi
  read -r old new <"$state_file"
  [[ "$old $new" =~ ^(8081\ 8082|8082\ 8081)$ ]] || { log "$state_file is not two API ports"; exit 1; }
  roll_back || exit 1
  log "all traffic is back on $old; sereno-api@$new is stopped"
  exit 0
fi

[ -x "$root/$version/api" ] || { log "api $version is not installed"; exit 1; }
if [ -e "$state_file" ]; then
  log "not starting: an interrupted canary left $state_file; run sereno-deploy rollback api first"
  exit 1
fi

started_at="$(now)"
state=idle
work="$(mktemp -d)"
: >"$work/verdicts"

# Sets reason and fails unless the Collector runs and Grafana's rules for this environment pass the gate.
alerts_ok() {
  local rules_json
  if ! systemctl is-active --quiet otelcol.service; then
    reason="the Collector is not running, so the rules see no data"
    return 1
  fi
  if ! rules_json="$(printf '%s\n' "$grafana_auth" | curl -fsS --max-time 10 --retry 2 --retry-all-errors -K - "$GRAFANA_URL/api/prometheus/grafana/api/v1/rules")"; then
    reason="Grafana's rules could not be read"
    return 1
  fi
  if ! reason="$(jq -e --argjson rules "$gate_rules" --arg env "$SERENO_ENV" -f "$jq_dir/grafana-alerts-ok.jq" <<<"$rules_json" 2>&1 >/dev/null)"; then
    reason="${reason//$'\n'/; }"
    return 1
  fi
}

# Sets reason and fails unless the new instance runs and answers /readyz itself: at weight 0 Caddy skips an
# unhealthy upstream, so the access log alone could miss it. A stopped instance fails at once; /readyz must
# fail in two consecutive minutes, so one blip does not roll back.
readyz_failures=0
new_instance_ok() {
  if ! systemctl is-active --quiet "sereno-api@$new.service"; then
    reason="sereno-api@$new is not running"
    return 1
  fi
  if curl -fs -o /dev/null --max-time 5 --retry 2 --retry-delay 1 --retry-all-errors "http://127.0.0.1:$new/readyz"; then
    readyz_failures=0
    return 0
  fi
  readyz_failures=$((readyz_failures + 1))
  reason="sereno-api@$new does not answer /readyz"
  if [ "$readyz_failures" -lt 2 ]; then
    log "$reason (once; it must fail twice in a row to roll back)"
    return 0
  fi
  reason="$reason in two consecutive minutes"
  return 1
}

# Appends the complete access log lines written since the last read, reduced to what the verdict reads: the
# old release's only during the canary phase (its baseline), the new release's into the current phase's file.
# A 5xx without an upstream is the new release's. A text/event-stream response lasts as long as its stream,
# so it is marked to stay out of the latency. Caddy rolls the log at 100 MiB, so a log shorter than what was
# read is a new one, read from its start; the lines of the minute it rolled in are lost.
collect() {
  local size partial
  if [ "$(($(wc -c <"$access_log")))" -lt "$log_read" ]; then
    log_read=0
  fi
  tail -c +$((log_read + 1)) "$access_log" >"$work/chunk"
  size=$(($(wc -c <"$work/chunk")))
  partial=0
  # A line Caddy is still writing is read next time.
  if [ "$size" -gt 0 ] && [ -n "$(tail -c 1 "$work/chunk")" ]; then
    partial=$(($(tail -n 1 "$work/chunk" | wc -c)))
  fi
  [ "$size" -gt "$partial" ] || return 0
  head -c $((size - partial)) "$work/chunk" |
    jq -cR --arg new "127.0.0.1:$new" 'fromjson? | objects | select(.status | type == "number")
      | {
          upstream: (if (.upstream // "") != "" then .upstream elif .status >= 500 then $new else null end),
          status,
          duration,
          stream: ((.resp_headers["Content-Type"][0]? // "") | startswith("text/event-stream"))
        }
      | select(.upstream != null)' >"$work/lines"
  if [ "$phase" = canary ]; then
    grep -F "\"upstream\":\"127.0.0.1:$old\"" "$work/lines" >>"$work/old" || true
  fi
  grep -F "\"upstream\":\"127.0.0.1:$new\"" "$work/lines" >>"$work/new" || true
  log_read=$((log_read + size - partial))
}

# observe <phase> <minutes>: one entry in the verdicts per minute; fails at the first failing check.
observe() {
  local minute entry verdict
  for minute in $(seq "$2"); do
    pause 60 &
    wait "$!"
    collect
    entry="$(jq -nc --arg phase "$1" --argjson minute "$minute" --arg at "$(now)" '{phase: $phase, minute: $minute, at: $at}')"
    if ! new_instance_ok || ! alerts_ok; then
      jq -c --arg reason "$reason" '. + {alerts_ok: false, reason: $reason}' <<<"$entry" >>"$work/verdicts"
      log "minute $minute of the $1 phase: $reason"
      return 1
    fi
    entry="$(jq -c '. + {alerts_ok: true}' <<<"$entry")"
    # The decision needs at least three minutes of traffic.
    if [ "$minute" -ge 3 ]; then
      verdict="$(cat "$work/old" "$work/new" | jq -sc --arg new "127.0.0.1:$new" --arg old "127.0.0.1:$old" \
        --argjson min_requests "$min_requests" -f "$jq_dir/canary-verdict.jq")"
      entry="$(jq -c --argjson verdict "$verdict" '. + $verdict' <<<"$entry")"
    fi
    echo "$entry" >>"$work/verdicts"
    if [ "$(jq -r '.verdict // ""' <<<"$entry")" = ROLLBACK ]; then
      log "minute $minute of the $1 phase: $(jq -r .reason <<<"$entry")"
      return 1
    fi
  done
}

result() {
  jq -nc --arg status "$1" --arg started_at "$started_at" --arg finished_at "$(now)" \
    --argjson rollback_seconds "${rollback_seconds:-null}" --slurpfile verdicts "$work/verdicts" \
    '{status: $status, started_at: $started_at, finished_at: $finished_at, rollback_seconds: $rollback_seconds, verdicts: $verdicts}'
}

# Every exit after the new instance started, whether a failed check, an error or a catchable signal, rolls
# back unless the release was promoted. SIGKILL is left to sereno-canary rollback.
on_exit() {
  local status=$?
  set +e
  if [ "$state" = started ]; then
    rollback_seconds=0
    systemctl disable --now "sereno-api@$new.service" || log "sereno-api@$new.service did not stop"
    rm -f "$state_file"
    result ROLLED_BACK
    status=1
  elif [ "$state" = shifted ]; then
    if roll_back; then result ROLLED_BACK; else result ROLLBACK_FAILED; fi
    status=1
  fi
  rm -rf "$work"
  exit "$status"
}
trap on_exit EXIT

grafana_auth="$(aws secretsmanager get-secret-value --secret-id "$GRAFANA_TOKENS_SECRET_ID" --query SecretString --output text |
  jq -r '.alerting_read_token | select(type == "string" and test("^[A-Za-z0-9._~+/=-]{16,}$")) | "header = \"Authorization: Bearer \(.)\""')" || true
[ -n "$grafana_auth" ] || { log "grafana/tokens holds no alerting_read_token"; exit 1; }
alerts_ok || { log "not starting: $reason"; exit 1; }

live_config="$(curl -fsS --max-time 10 --unix-socket "$admin_socket" http://localhost/config/)" ||
  { log "cannot read Caddy's config"; exit 1; }
new="$(jq -r -f "$jq_dir/idle-port.jq" <<<"$live_config")" || { log "not starting: no idle port"; exit 1; }
old=$((new == 8081 ? 8082 : 8081))
# weights.env is what a Caddy restart applies; it must say what Caddy runs.
expected="$(printf 'W8081=%s W8082=%s' $((new == 8081 ? 0 : 100)) $((new == 8081 ? 100 : 0)))"
[ "$(grep -E '^W808[12]=' "$weights_file" | sort | paste -sd' ' -)" = "$expected" ] ||
  { log "not starting: $weights_file is not $expected, as Caddy runs"; exit 1; }

# Written before the new instance can hold traffic, removed only once it holds none or the old one is
# no longer needed: while it exists, the old instance runs.
mkdir -p "$(dirname "$state_file")"
echo "$old $new" >"$state_file"
# rename(2) replaces the link in one step.
ln -sfn "$version" "$root/$new.new"
python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$root/$new.new" "$root/$new"
state=started
systemctl enable "sereno-api@$new.service"
systemctl restart "sereno-api@$new.service"

deadline=$((SECONDS + 120))
for attempt in $(seq 60); do
  curl -fs -o /dev/null --max-time 2 "http://127.0.0.1:$new/readyz" && break
  if [ "$attempt" -eq 60 ] || [ "$SECONDS" -ge "$deadline" ]; then
    log "api $version on $new did not answer /readyz within 120 s"
    exit 1
  fi
  pause 2
done

log_read=$(($(wc -c <"$access_log")))
: >"$work/old"
: >"$work/new"
phase=canary
state=shifted
set_weights 90 10 || { log "Caddy did not take the canary's weights"; exit 1; }
shifted_at="$(date +%s)"
observe canary 10

collect
phase=full
: >"$work/new"
set_weights 0 100 || { log "Caddy did not take the full weights"; exit 1; }
observe full 15

# Little traffic is no reason to wait, but traffic that stopped reaching the new release is.
if [ "$(jq -r '.verdict // ""' <<<"$(tail -n 1 "$work/verdicts")")" = INSUFFICIENT_TRAFFIC ] &&
  [ "$(wc -l <"$work/old")" -ge "$min_requests" ]; then
  reason="the new release served fewer than $min_requests requests in 15 minutes at 100 %, after the old one served $(($(wc -l <"$work/old"))) in the canary phase"
  jq -nc --arg at "$(now)" --arg reason "$reason" '{phase: "full", at: $at, verdict: "ROLLBACK", reason: $reason}' >>"$work/verdicts"
  log "$reason"
  exit 1
fi

state=promoted
rm -f "$state_file"
# The release serves either way; an old instance left running only holds memory until the next deploy.
systemctl disable --now "sereno-api@$old.service" || log "sereno-api@$old.service did not stop"
result PROMOTED

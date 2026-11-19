#!/usr/bin/env bash
# sereno-canary <version>: moves the API's traffic to an installed release through a canary on the idle port.
#   1. Refuses, changing nothing, unless the Collector runs (otherwise the rules see no data), the Grafana
#      gate passes, and Caddy's live config and /etc/caddy/weights.env agree on which port is idle.
#   2. Points /opt/sereno/api/<idle port> at the release, starts sereno-api@<idle port> and waits up to
#      120 s for its /readyz.
#   3. Weights 90/10 for 10 minutes, then 0/100 for 15, each written to weights.env and applied with
#      `systemctl reload caddy`, a graceful config change that keeps open connections
#      (https://caddyserver.com/docs/command-line#caddy-reload). Every minute the gate is checked again and,
#      from a phase's third minute, canary-verdict.jq judges the phase's traffic in the access log. Any
#      failure rolls back at once: the old instance, still running, takes all traffic and the new one stops.
#   4. Stops the old instance.
# Prints {"status": "PROMOTED"|"ROLLED_BACK", "started_at", "finished_at", "rollback_seconds", "verdicts"} on
# stdout; rollback_seconds runs from the new release's first traffic to its last (0 if it never had any).
# Exits 0 only when promoted; 1 otherwise, also when it refuses to start (then it prints no result).
# The gate (grafana-alerts-ok.jq) needs unverified-figures and api-down Normal in this environment; Grafana
# unreachable counts as failing. Its read token comes from grafana/tokens (alerting_read_token) and reaches
# curl on stdin, never in argv.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $(basename "$0") <version>" >&2; exit 2; }
version="$1"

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
gate_rules='["unverified-figures","api-down"]'

log() { echo "sereno-canary: $*" >&2; }
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }

[ -x "$root/$version/api" ] || { log "api $version is not installed"; exit 1; }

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

# weights <weight of the old port> <weight of the new port>: writes weights.env in one rename and reloads Caddy.
weights() {
  local w8081="$1" w8082="$2"
  if [ "$new" = 8081 ]; then w8081="$2" w8082="$1"; fi
  printf 'W8081=%s\nW8082=%s\n' "$w8081" "$w8082" >"$weights_file.new"
  mv "$weights_file.new" "$weights_file"
  systemctl reload caddy.service
}

# Appends the complete access log lines written since the last read, reduced to what the verdict reads: the
# old release's only during the canary phase (its baseline), the new release's into the current phase's file.
# Caddy rolls the log at 100 MiB, so a log shorter than what was read is a new one, read from its start; the
# lines of the minute it rolled in are lost.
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
    jq -cR 'fromjson? | objects | select(.upstream != null) | {upstream, status, duration}' >"$work/lines"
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
    sleep 60 &
    wait "$!"
    collect
    entry="$(jq -nc --arg phase "$1" --argjson minute "$minute" --arg at "$(now)" '{phase: $phase, minute: $minute, at: $at}')"
    if ! alerts_ok; then
      jq -c --arg reason "$reason" '. + {alerts_ok: false, reason: $reason}' <<<"$entry" >>"$work/verdicts"
      log "minute $minute of the $1 phase: $reason"
      return 1
    fi
    entry="$(jq -c '. + {alerts_ok: true}' <<<"$entry")"
    # The decision needs at least three minutes of traffic.
    if [ "$minute" -ge 3 ]; then
      verdict="$(cat "$work/old" "$work/new" | jq -sc --arg new "127.0.0.1:$new" --arg old "127.0.0.1:$old" -f "$jq_dir/canary-verdict.jq")"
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

# Every exit after the new instance started, whether a failed check, an error or a terminating signal (an SSM
# command timeout; bash runs the EXIT trap for those too), rolls back unless the release was promoted.
on_exit() {
  local status=$?
  set +e
  if [ "$state" = started ] || [ "$state" = shifted ]; then
    if [ "$state" = shifted ]; then
      weights 100 0 || log "Caddy did not reload; its health checks stop sending traffic to the stopped instance"
      rollback_seconds=$(($(date +%s) - shifted_at))
    else
      rollback_seconds=0
    fi
    systemctl disable --now "sereno-api@$new.service"
    result ROLLED_BACK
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

# rename(2) replaces the link in one step.
ln -sfn "$version" "$root/$new.new"
python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$root/$new.new" "$root/$new"
state=started
systemctl enable "sereno-api@$new.service"
systemctl restart "sereno-api@$new.service"

deadline=$((SECONDS + 120))
for attempt in $(seq 60); do
  curl -fsS -o /dev/null --max-time 2 "http://127.0.0.1:$new/readyz" && break
  if [ "$attempt" -eq 60 ] || [ "$SECONDS" -ge "$deadline" ]; then
    log "api $version on $new did not answer /readyz within 120 s"
    exit 1
  fi
  sleep 2
done

log_read=$(($(wc -c <"$access_log")))
: >"$work/old"
: >"$work/new"
phase=canary
shifted_at="$(date +%s)"
state=shifted
weights 90 10
observe canary 10

collect
phase=full
: >"$work/new"
weights 0 100
observe full 15

state=promoted
# The release serves either way; an old instance left running only holds memory until the next deploy.
systemctl disable --now "sereno-api@$old.service" || log "sereno-api@$old.service did not stop"
result PROMOTED

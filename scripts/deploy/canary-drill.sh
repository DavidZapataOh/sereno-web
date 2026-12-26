#!/usr/bin/env bash
# The rollback drill, in staging: a drill build of the API (version drill-<commit>, built with the
# fault-injection feature) goes through the same canary as a release while it answers 5 % of requests with a
# 500, and the drill passes only if the canary rolls it back in time (jq/drill-timeline.jq: ROLLED_BACK within
# 720 s of first getting traffic, its 5xx seen for at most 600 s).
#   1. /etc/sereno/drill.env on the host sets FAULT_5XX_RATIO=0.05. Every sereno-api@ instance reads it, but
#      only a drill build acts on it, so only the canary's instance fails. It is removed at the end, whatever
#      happened.
#   2. oha sends 50 requests a second to the API's /readyz from here, for at most 20 minutes, so both
#      instances get traffic to compare.
#   3. canary-on-host.sh runs the canary, and its rollback when it gives no result.
#   4. jq/errors-window.jq reads the 5xx Caddy logged meanwhile from the host's access log. It reads only the
#      current file: when Caddy rolls the log (at 100 MiB) during the drill, the lines before the roll are not
#      counted, so the window can come out shorter than it was, or empty, which fails the drill.
# Writes the report to <out-dir>/drill.json and prints it on one line.
# Exits 0 only when the drill passes, 1 otherwise and 2 on bad arguments.
# Usage: canary-drill.sh <drill-version> <sha256> <out-dir>
set -euo pipefail

usage() { echo "usage: $(basename "$0") drill-<commit> <sha256> <out-dir>" >&2; exit 2; }

[ $# -eq 3 ] || usage
version="$1" sha256="$2" out="$3"
[[ "$version" =~ ^drill-[0-9a-f]{40}$ ]] || usage
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || usage

here="$(cd "$(dirname "$0")" && pwd)"
ssm_run="$here/../../infra/scripts/ssm-run.sh"
url=https://api.staging.sereno.finance/readyz
drill_env=/etc/sereno/drill.env
# Sent inline in single quotes, without its comments.
errors_filter="$(grep -v '^#' "$here/jq/errors-window.jq")"
mkdir -p "$out"

host="$("$here/host-id.sh" staging)"

load=""
finish() {
  if [ -n "$load" ]; then
    kill "$load" 2>/dev/null || true
    wait "$load" 2>/dev/null || true
  fi
  "$ssm_run" "$host" 120 "rm -f $drill_env" >&2 || echo "$drill_env could not be removed from $host" >&2
}
trap finish EXIT

"$ssm_run" "$host" 120 "printf 'FAULT_5XX_RATIO=0.05\n' >$drill_env" >&2 ||
  { echo "fault injection could not be switched on; no canary ran" >&2; exit 1; }

oha -z 20m -q 50 --no-tui "$url" >"$out/oha.log" 2>&1 &
load=$!

from="$(date +%s)"
result="$("$here/canary-on-host.sh" staging "$version" "$sha256")" || true
to="$(date +%s)"
kill "$load" 2>/dev/null || true
wait "$load" 2>/dev/null || true
load=""

errors="$("$ssm_run" "$host" 300 "jq -ncR --argjson from $from --argjson to $to '$errors_filter' /var/log/caddy/access.log")" || errors=null
jq -e 'type == "object"' <<<"$errors" >/dev/null 2>&1 || errors=null
jq -e 'type == "object"' <<<"$result" >/dev/null 2>&1 || result=null

jq -n --argjson canary "$result" --argjson errors "$errors" '{canary: $canary, errors_5xx: $errors}' |
  jq -f "$here/jq/drill-timeline.jq" >"$out/drill.json"
jq -c . "$out/drill.json"
jq -e .passed "$out/drill.json" >/dev/null

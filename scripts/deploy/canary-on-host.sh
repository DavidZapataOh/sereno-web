#!/usr/bin/env bash
# Puts an API release in service on an environment's host through its canary (sereno-deploy canary api, run
# with Run Command by infra/scripts/ssm-run.sh) and prints the result, one JSON line:
#   - sereno-canary's own: {"status": "PROMOTED" | "ROLLED_BACK" | "ROLLBACK_FAILED", "started_at",
#     "finished_at", "rollback_seconds", "verdicts"}; a rollback it did itself.
#   - {"status": "NO_RESULT", "rollback": "done" | "failed" | "skipped"} when it gave none: it refused to
#     start, or was killed (Run Command's timeout or a cancel ends it with SIGKILL, which no trap catches), so
#     `sereno-deploy rollback api` finishes it (nothing to do when it never moved traffic); skipped when the
#     host could not run commands at all, so nothing ran.
# The decision rests on that status, never on an exit code from the host. The Run Command gets 45 minutes:
# the canary needs up to 27, plus readiness and each minute's checks.
# Exits 0 only when the release was promoted, 1 otherwise and 2 on bad arguments.
# Usage: canary-on-host.sh <staging|prod> <version> <sha256>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <staging|prod> <version> <sha256>" >&2; exit 2; }

[ $# -eq 3 ] || usage
env="$1" version="$2" sha256="$3"
[[ "$env" =~ ^(staging|prod)$ ]] || usage
[[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || usage

here="$(cd "$(dirname "$0")" && pwd)"
ssm_run="$here/../../infra/scripts/ssm-run.sh"
# A wait of 45 minutes needs no faster polling.
export SSM_POLL_SECONDS="${SSM_POLL_SECONDS:-15}"

host="$("$here/host-id.sh" "$env")"
out="$(mktemp)"
trap 'rm -f "$out"' EXIT

code=0
"$ssm_run" "$host" 2700 "sereno-deploy canary api $version $sha256" >"$out" || code=$?
# The result is the canary's last line on stdout; anything cut short is no result.
result="$(jq -cR 'fromjson? | objects | select(.status | IN("PROMOTED", "ROLLED_BACK", "ROLLBACK_FAILED"))' "$out" | tail -n 1)"

if [ -z "$result" ]; then
  if [ "$code" -eq 3 ]; then
    rollback=skipped
  else
    echo "the canary of api $version gave no result; finishing it with sereno-deploy rollback api" >&2
    if "$ssm_run" "$host" 600 "sereno-deploy rollback api" >&2; then rollback="done"; else rollback=failed; fi
  fi
  result="$(jq -nc --arg rollback "$rollback" '{status: "NO_RESULT", rollback: $rollback}')"
fi

echo "$result"
[ "$(jq -r .status <<<"$result")" = PROMOTED ]

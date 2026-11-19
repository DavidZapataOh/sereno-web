#!/usr/bin/env bash
# Sums up a prod deploy of a service for its pull request comment and its alert, from the canary's result
# file (canary-on-host.sh's output; empty or cut short when its step never finished) and the outcomes of the
# deploy's stages, in order: checkout, release, credentials, gate, install, migrate, canary and record (the
# deployed commit), and of the rollback step that finishes a canary cut short. Prints {"failed_stage", "status", "needs_person"}: failed_stage is the first stage
# that did not succeed (null when none), status the canary's (null without a result), and needs_person true
# when traffic may still be on a release nobody vouches for: ROLLBACK_FAILED, a NO_RESULT whose rollback
# failed, or a canary cut short that the rollback step did not finish.
# Exits 2 on bad arguments.
# Usage: deploy-outcome.sh <canary.json> checkout=<outcome> release=… credentials=… gate=… install=… migrate=…
#        canary=… record=… rollback=…
set -euo pipefail

usage() { echo "usage: $(basename "$0") <canary.json> <stage>=<success|failure|cancelled|skipped>..." >&2; exit 2; }

[ $# -ge 2 ] && [ -f "$1" ] || usage
result_file="$1"
shift
outcomes='{}'
for arg in "$@"; do
  [[ "$arg" =~ ^(checkout|release|credentials|gate|install|migrate|canary|record|rollback)=(success|failure|cancelled|skipped)$ ]] || usage
  outcomes="$(jq -c --arg stage "${BASH_REMATCH[1]}" --arg outcome "${BASH_REMATCH[2]}" '.[$stage] = $outcome' <<<"$outcomes")"
done

result="$(jq -cR 'fromjson? | objects | select(.status | type == "string")' "$result_file" | tail -n 1)"
jq -n --argjson outcomes "$outcomes" --argjson result "${result:-null}" '
  ([("checkout", "release", "credentials", "gate", "install", "migrate", "canary", "record") | select($outcomes[.] != null and $outcomes[.] != "success")] | first) as $failed
  | ($result.status // null) as $status
  | {
      failed_stage: $failed,
      status: $status,
      needs_person: (
        $status == "ROLLBACK_FAILED"
        or ($status == "NO_RESULT" and $result.rollback == "failed")
        or ($status == null and ($outcomes.canary // "skipped") != "skipped" and $outcomes.rollback != "success")
      )
    }'

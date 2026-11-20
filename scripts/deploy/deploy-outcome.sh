#!/usr/bin/env bash
# Sums up a prod deploy of a service for its pull request comment and its alert, from the result file of the
# stage that puts the release in service (the API's canary, canary-on-host.sh; the worker's rollout,
# sereno-worker-rollout; empty or cut short when its step never finished) and the outcomes of the deploy's
# stages, in the order given: the API's checkout, release, credentials, gate, install, migrate, canary,
# record (the deployed commit) and validator (the restore validator's install); the worker's checkout, release, credentials, gate, slot, install, rollout,
# record and retire; and of the rollback step that finishes a canary or rollout cut short.
# The result is the file's last JSON line with a status: the rollback step appends its own result to a rollout
# cut short. Prints {"failed_stage", "status", "needs_person"}, plus the rollout's "stranded" when it has one:
# failed_stage is the first stage that did not succeed, a canary or rollout whose result is PROMOTED aside (null when none), status the result's (null without a
# result), and needs_person true when work may still go to a release nobody vouches for: ROLLBACK_FAILED, a
# NO_RESULT whose rollback failed, a canary or rollout cut short that the rollback step did not finish, or a
# rolled-back rollout that left workflows pinned to its build (stranded above 0, or null: not counted).
# Exits 2 on bad arguments.
# Usage: deploy-outcome.sh <result.json> <stage>=<outcome>... rollback=<outcome>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <result.json> <stage>=<success|failure|cancelled|skipped>..." >&2; exit 2; }

[ $# -ge 2 ] && [ -f "$1" ] || usage
result_file="$1"
shift
stages='[]'
outcomes='{}'
for arg in "$@"; do
  [[ "$arg" =~ ^(checkout|release|credentials|gate|slot|install|migrate|canary|rollout|record|retire|validator|rollback)=(success|failure|cancelled|skipped)$ ]] || usage
  stage="${BASH_REMATCH[1]}"
  outcomes="$(jq -c --arg stage "$stage" --arg outcome "${BASH_REMATCH[2]}" '.[$stage] = $outcome' <<<"$outcomes")"
  [ "$stage" = rollback ] || stages="$(jq -c --arg stage "$stage" '. + [$stage]' <<<"$stages")"
done

result="$(jq -cR 'fromjson? | objects | select(.status | type == "string")' "$result_file" | tail -n 1)"
jq -n --argjson stages "$stages" --argjson outcomes "$outcomes" --argjson result "${result:-null}" '
  ($result.status // null) as $status
  # A canary or rollout whose last result (its own, or the step that finished it) is PROMOTED did not fail.
  | ([$stages[] | select($outcomes[.] != "success" and ((IN("canary", "rollout") and $status == "PROMOTED") | not))] | first) as $failed
  | ($outcomes.canary // $outcomes.rollout // "skipped") as $in_service
  | ($result | type == "object" and has("stranded")) as $counted
  | {
      failed_stage: $failed,
      status: $status,
      needs_person: (
        $status == "ROLLBACK_FAILED"
        or ($status == "NO_RESULT" and $result.rollback == "failed")
        or ($status == null and $in_service != "skipped" and $outcomes.rollback != "success")
        or ($counted and ($result.stranded == null or $result.stranded > 0))
      )
    }
  + (if $counted then {stranded: $result.stranded} else {} end)'

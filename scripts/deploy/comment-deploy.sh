#!/usr/bin/env bash
# Comments a prod deploy's outcome on the pull request merged as $GITHUB_SHA, if any: the service, its version
# ($VERSION, else the commit), the status or the stage that failed, the run, and the result of the stage that
# put it in service (<result.json>, the canary's or the rollout's, named <result-name>). Reads GH_TOKEN,
# GITHUB_REPOSITORY, GITHUB_SHA and RUN_URL. A rollout that left workflows pinned to its build (stranded in the
# outcome) says how many, and where the runbook is. Exits 2 on bad arguments.
# Usage: comment-deploy.sh <service> <result-name> <result.json> <outcome.json>
set -euo pipefail

[ $# -eq 4 ] && [[ "$1" =~ ^(api|worker)$ ]] && [[ "$2" =~ ^(canary|rollout)$ ]] && [ -f "$3" ] && [ -f "$4" ] ||
  { echo "usage: $(basename "$0") <api|worker> <canary|rollout> <result.json> <outcome.json>" >&2; exit 2; }
service="$1" name="$2" result="$3" outcome="$4"

pr="$(gh api "repos/$GITHUB_REPOSITORY/commits/$GITHUB_SHA/pulls" --jq '[.[] | select(.merged_at != null)][0].number // empty')"
if [ -z "$pr" ]; then
  echo "No merged pull request has $GITHUB_SHA."
  exit 0
fi
stage="$(jq -r '.failed_stage // empty' "$outcome")"
status="$(jq -r '.status // empty' "$outcome")"
body="$(mktemp)"
trap 'rm -f "$body"' EXIT
{
  if [ -z "$stage" ]; then
    echo "Deploy of $service \`${VERSION:-$GITHUB_SHA}\` to prod: **${status}** ([run]($RUN_URL))."
  else
    echo "Deploy of $service \`${VERSION:-$GITHUB_SHA}\` to prod failed at **${stage}**${status:+ ($name: $status)} ([run]($RUN_URL))."
  fi
  if jq -e 'has("stranded") and .stranded != 0' "$outcome" >/dev/null; then
    echo
    echo "$(jq -r '.stranded // "An unknown number of"' "$outcome") workflows started on this build stay pinned to it without a worker: reset them onto the current version (infra/README.md, \"Stranded workflows\")."
  fi
  if jq -e .needs_person "$outcome" >/dev/null; then
    echo
    echo "Work may still reach this release: an issue is open for it."
  fi
  if [ -s "$result" ]; then
    echo
    echo '```json'
    jq . "$result" 2>/dev/null || echo null
    echo '```'
  fi
} >"$body"
gh pr comment "$pr" --repo "$GITHUB_REPOSITORY" --body-file "$body"

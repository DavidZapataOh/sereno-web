#!/usr/bin/env bash
# What production-checks.yml tests, read from Vercel's API by the deployment's id (GET /v13/deployments/{id})
# rather than taken from the dispatch payload, so only a ready deployment of the project ever receives the
# protection-bypass secret. Prints, for $GITHUB_OUTPUT, url= (https), sha= (the commit it was built from) and
# environment= (production or preview).
# Reads VERCEL_TOKEN, VERCEL_TEAM_ID and VERCEL_PROJECT_ID; the token reaches curl on stdin, never in argv.
# Exits 1 when the deployment cannot be read, is not READY, belongs to another project or has no GitHub commit;
# 2 on bad arguments or settings.
# Usage: vercel-deployment.sh <deployment id>
set -euo pipefail

usage() { echo "usage: VERCEL_TOKEN=… VERCEL_TEAM_ID=… VERCEL_PROJECT_ID=… $(basename "$0") <deployment id>" >&2; exit 2; }

[ $# -eq 1 ] && [[ "$1" =~ ^dpl_[A-Za-z0-9]+$ ]] || usage
[[ "${VERCEL_TOKEN:-}" =~ ^[A-Za-z0-9_-]{16,}$ ]] && [[ "${VERCEL_TEAM_ID:-}" =~ ^team_[A-Za-z0-9]+$ ]] &&
  [[ "${VERCEL_PROJECT_ID:-}" =~ ^prj_[A-Za-z0-9]+$ ]] || usage

if ! deployment="$(printf 'header = "Authorization: Bearer %s"\n' "$VERCEL_TOKEN" |
  curl -fsS --max-time 15 --retry 2 --retry-all-errors -K - "https://api.vercel.com/v13/deployments/$1?teamId=$VERCEL_TEAM_ID")"; then
  echo "Vercel's deployment $1 could not be read" >&2
  exit 1
fi

jq -er --arg project "$VERCEL_PROJECT_ID" '
  if .projectId != $project then "\(.id) belongs to another project\n" | halt_error(1)
  elif .readyState != "READY" then "\(.id) is \(.readyState), not READY\n" | halt_error(1)
  elif (.meta.githubCommitSha // "" | test("^[0-9a-f]{40}$") | not) then "\(.id) was not built from a GitHub commit\n" | halt_error(1)
  else "url=https://\(.url)", "sha=\(.meta.githubCommitSha)", "environment=\(if .target == "production" then "production" else "preview" end)"
  end' <<<"$deployment"

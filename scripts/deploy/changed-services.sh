#!/usr/bin/env bash
# Prints, for each service the prod deploy ships, whether to ship it at <head>: one "<service>=true|false"
# line each, for $GITHUB_OUTPUT, and why on stderr. Each service is compared with its deployed commit, the
# one its last promoted release was built from (deployed-commit.sh; none before the first):
#   - <head> has no services/<service>: it does not ship (the service is not built yet).
#   - none: it ships.
#   - <head> descends from it: it ships when its inputs (what its binary is built from) changed since.
#   - otherwise (a re-run of a run older than the deployed release, or a commit this history lacks): it does
#     not ship, since that would replace a newer release with an older one.
# With SERVICE_INPUTS set it prints the inputs instead, one glob per line, as the workflow's paths list them.
# Exits 2 on bad arguments.
# Usage: changed-services.sh <head> <service>=<deployed commit|none>...   (every service, once)
set -euo pipefail

shared="crates/** Cargo.lock Cargo.toml rust-toolchain.toml infra/build/** infra/host/build-release.sh"
declare -A inputs=(
  # The restore validator ships with the API (deploy-prod.yml).
  [api]="services/api/** services/restore-validator/** $shared"
  [worker]="services/worker/** $shared"
)

if [ -n "${SERVICE_INPUTS:-}" ]; then
  for service in "${!inputs[@]}"; do tr ' ' '\n' <<<"${inputs[$service]}"; done
  exit 0
fi

usage() { echo "usage: $(basename "$0") <head> <service>=<deployed commit|none>... ($(printf '%s ' "${!inputs[@]}"))" >&2; exit 2; }

[ $# -eq $((${#inputs[@]} + 1)) ] || usage
head="$1"
shift
declare -A deployed=()
for arg in "$@"; do
  [[ "$arg" =~ ^([a-z-]+)=(none|[0-9a-f]{40})$ ]] && [ -n "${inputs[${BASH_REMATCH[1]}]:-}" ] || usage
  deployed[${BASH_REMATCH[1]}]="${BASH_REMATCH[2]}"
done
[ "${#deployed[@]}" -eq "${#inputs[@]}" ] || usage

for service in $(printf '%s\n' "${!inputs[@]}" | sort); do
  base="${deployed[$service]}"
  if ! git cat-file -e "$head:services/$service/Cargo.toml" 2>/dev/null; then
    echo "$service: not shipped: $head has no services/$service" >&2
    changed=false
  elif [ "$base" = none ]; then
    echo "$service: never deployed; shipping" >&2
    changed=true
  elif ! git merge-base --is-ancestor "$base" "$head" 2>/dev/null; then
    echo "$service: not shipped: $head does not descend from the deployed $base (a re-run of an older run?)" >&2
    changed=false
  else
    read -ra globs <<<"${inputs[$service]}"
    if [ -n "$(git diff --name-only "$base" "$head" -- "${globs[@]/#/:(glob)}")" ]; then
      echo "$service: changed since the deployed $base; shipping" >&2
      changed=true
    else
      echo "$service: nothing to ship since $base" >&2
      changed=false
    fi
  fi
  echo "$service=$changed"
done

#!/usr/bin/env bash
# Prints, for each service the prod deploy ships, whether its inputs (what its binary is built from) changed
# between <base>, the commit the last successful deploy ran for, and <head>: one "<service>=true|false" line
# each, for $GITHUB_OUTPUT. Diffing from the last deploy, not from the push, keeps the changes of a push whose
# own run was replaced while pending. Without a base in <head>'s history every service is deployed.
# With SERVICE_INPUTS set it prints the inputs instead, one glob per line, as the workflow's paths list them.
# Exits 2 on bad arguments.
# Usage: changed-services.sh <base or ""> <head>
set -euo pipefail

declare -A inputs=(
  [api]="services/api/** crates/** Cargo.lock Cargo.toml rust-toolchain.toml infra/build/** infra/host/build-release.sh"
)

if [ -n "${SERVICE_INPUTS:-}" ]; then
  for service in "${!inputs[@]}"; do tr ' ' '\n' <<<"${inputs[$service]}"; done
  exit 0
fi

[ $# -eq 2 ] || { echo "usage: $(basename "$0") <base or \"\"> <head>" >&2; exit 2; }
base="$1" head="$2"

for service in $(printf '%s\n' "${!inputs[@]}" | sort); do
  changed=true
  if [ -n "$base" ] && git merge-base --is-ancestor "$base" "$head" 2>/dev/null; then
    read -ra globs <<<"${inputs[$service]}"
    pathspecs=("${globs[@]/#/:(glob)}")
    [ -n "$(git diff --name-only "$base" "$head" -- "${pathspecs[@]}")" ] || changed=false
  fi
  echo "$service=$changed"
done

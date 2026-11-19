#!/usr/bin/env bash
# Prints the instance id of an environment's host, from its SSM contract parameter
# /sereno/<env>/host/instance_id (infra/modules/platform), for infra/scripts/ssm-run.sh.
# Exits 1 when the environment has no host (prod disabled, staging down) or the parameter cannot be read,
# and 2 on bad arguments.
# Usage: host-id.sh <staging|prod>
set -euo pipefail

[ $# -eq 1 ] && [[ "$1" =~ ^(staging|prod)$ ]] || { echo "usage: $(basename "$0") <staging|prod>" >&2; exit 2; }
env="$1"

error="$(mktemp)"
trap 'rm -f "$error"' EXIT
# stderr apart, so a warning from the CLI never reads as part of the id.
if ! id="$(aws ssm get-parameter --name "/sereno/$env/host/instance_id" --query Parameter.Value --output text 2>"$error")"; then
  grep -q ParameterNotFound "$error" && { echo "$env has no host" >&2; exit 1; }
  cat "$error" >&2
  exit 1
fi
cat "$error" >&2
[[ "$id" =~ ^i-[0-9a-f]{8,17}$ ]] || { echo "/sereno/$env/host/instance_id holds no instance id" >&2; exit 1; }
echo "$id"

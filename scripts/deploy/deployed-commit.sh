#!/usr/bin/env bash
# Reads or records the commit a service's deployed release was built from, in SSM
# /sereno/<env>/deployed/<service> (infra/bootstrap; "none" until the first). The prod deploy records it only
# after its canary promoted the release, and compares the next commits with it (changed-services.sh).
# get prints the commit, or none when there is none (also when the parameter is missing); set writes it.
# Exits 1 when the parameter cannot be read or holds something else, 2 on bad arguments.
# Usage: deployed-commit.sh get <env> <service> | set <env> <service> <commit>
set -euo pipefail

usage() { echo "usage: $(basename "$0") get <staging|prod> <api|worker> | set <staging|prod> <api|worker> <commit>" >&2; exit 2; }

case "${1:-} $#" in "get 3" | "set 4") ;; *) usage ;; esac
[[ "$2" =~ ^(staging|prod)$ ]] && [[ "$3" =~ ^(api|worker)$ ]] || usage
name="/sereno/$2/deployed/$3"

if [ "$1" = set ]; then
  [[ "$4" =~ ^[0-9a-f]{40}$ ]] || usage
  aws ssm put-parameter --name "$name" --value "$4" --type String --overwrite >/dev/null
  exit 0
fi

error="$(mktemp)"
trap 'rm -f "$error"' EXIT
if ! value="$(aws ssm get-parameter --name "$name" --query Parameter.Value --output text 2>"$error")"; then
  grep -q ParameterNotFound "$error" && { echo none; exit 0; }
  cat "$error" >&2
  exit 1
fi
[[ "$value" =~ ^(none|[0-9a-f]{40})$ ]] || { echo "$name holds no commit" >&2; exit 1; }
echo "$value"

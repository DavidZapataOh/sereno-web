#!/usr/bin/env bash
# Runs a command inside a member account through OrganizationAccountAccessRole.
# Usage: AWS_PROFILE=sereno in-account.sh <prod|staging> -- <cmd> [args...]
#
# The temporary credentials live only in this process's environment and the
# command's: never on disk, in output or in any argv.
set -euo pipefail

usage() {
  echo "usage: AWS_PROFILE=sereno $(basename "$0") <prod|staging> -- <cmd> [args...]" >&2
  exit 2
}

[ "${AWS_PROFILE:-}" = sereno ] || { echo "AWS_PROFILE must be sereno" >&2; exit 2; }
[ $# -ge 3 ] && [ "$2" = -- ] || usage
case "$1" in
  prod | staging) env_name="$1" ;;
  *) usage ;;
esac
shift 2

account_id="$(aws organizations list-accounts --output json |
  jq -r --arg name "sereno-$env_name" '.Accounts[] | select(.Name == $name) | .Id')"
[[ "$account_id" =~ ^[0-9]{12}$ ]] || { echo "account sereno-$env_name not found in the organization" >&2; exit 2; }

{
  read -r access_key_id
  read -r secret_access_key
  read -r session_token
} < <(aws sts assume-role \
  --role-arn "arn:aws:iam::$account_id:role/OrganizationAccountAccessRole" \
  --role-session-name "sereno-claude-$(date +%s)" \
  --duration-seconds 3600 \
  --output json |
  jq -r '.Credentials | .AccessKeyId, .SecretAccessKey, .SessionToken') || true

[ -n "${session_token:-}" ] || { echo "assume-role into sereno-$env_name failed" >&2; exit 1; }

(
  export AWS_ACCESS_KEY_ID="$access_key_id"
  export AWS_SECRET_ACCESS_KEY="$secret_access_key"
  export AWS_SESSION_TOKEN="$session_token"
  unset AWS_PROFILE
  exec "$@"
)

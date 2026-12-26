#!/usr/bin/env bash
# Revokes in Temporal Cloud every API key whose id is stored in a version of <api-key-secret>, labeled
# or not, so the keys a staging session minted do not outlive the secret its destroy deletes. It signs
# in with the rotator key in <rotator-secret> (Namespace Admin), which may read and delete the workers'
# keys by id but not list them. A key already gone counts as revoked. Key values are never printed:
# only key ids, which are not secret.
# Prints "revoked <id>", "gone <id>" or "failed <id> (<reason>)" per key; exits 0 when every key is
# revoked or gone, 1 when one is left, 2 on bad arguments or read errors.
# Usage: revoke-temporal-keys.sh <api-key-secret> <rotator-secret>
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $(basename "$0") <api-key-secret> <rotator-secret>" >&2; exit 2; }
secret="$1" rotator="$2"
# https://github.com/temporalio/api-cloud/blob/v0.27.0/temporal/api/cloud/cloudservice/v1/service.proto
api=https://saas-api.tmprl.cloud/cloud/api-keys
api_version=v0.27.0

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if ! aws secretsmanager list-secret-version-ids --secret-id "$secret" --include-deprecated \
  --output json >"$work/versions.json" 2>"$work/error"; then
  if grep -q ResourceNotFoundException "$work/error"; then
    echo "nothing to revoke"
    exit 0
  fi
  cat "$work/error" >&2
  exit 2
fi

# The value goes from the CLI straight into jq: the token is never held by the shell. A version
# without a value, or with one that is not a key secret, has no id to revoke.
ids=()
for version in $(jq -r '.Versions[].VersionId' "$work/versions.json"); do
  if id="$(aws secretsmanager get-secret-value --secret-id "$secret" --version-id "$version" \
    --query SecretString --output text 2>"$work/error" | jq -er '.key_id | strings' 2>/dev/null)"; then
    [[ " ${ids[*]-} " == *" $id "* ]] || ids+=("$id")
  elif [ -s "$work/error" ] && ! grep -q ResourceNotFoundException "$work/error"; then
    cat "$work/error" >&2
    exit 2
  fi
done
if [ "${#ids[@]}" -eq 0 ]; then
  echo "nothing to revoke"
  exit 0
fi

# The header file keeps the rotator key out of every argv.
(
  umask 077
  key="$(aws secretsmanager get-secret-value --secret-id "$rotator" --query SecretString --output text)"
  [ -n "$key" ] || { echo "$rotator is empty" >&2; exit 2; }
  printf 'Authorization: Bearer %s\n' "$key" >"$work/header"
)

# temporal <method> <url>: the HTTP status, 000 when no answer came within the limits; the body is left
# in $work/body. curl writes the status even when it fails, so its exit code adds nothing.
temporal() {
  curl -sS --connect-timeout 10 --max-time 30 -X "$1" -o "$work/body" -w '%{http_code}' \
    -H @"$work/header" -H "temporal-cloud-api-version: $api_version" "$2" || true
}

left=0
for id in "${ids[@]}"; do
  if ! [[ "$id" =~ ^[A-Za-z0-9_-]+$ ]]; then
    echo "failed $id (not a key id)"
    left=$((left + 1))
    continue
  fi
  status="$(temporal GET "$api/$id")"
  if [ "$status" = 404 ] || { [ "$status" = 200 ] &&
    jq -e '.apiKey.state | IN("RESOURCE_STATE_DELETING", "RESOURCE_STATE_DELETED")' "$work/body" >/dev/null; }; then
    echo "gone $id"
    continue
  fi
  if [ "$status" = 200 ]; then
    # Delete takes the key's current resource version (DeleteApiKeyRequest).
    version="$(jq -r '.apiKey.resourceVersion | @uri' "$work/body")"
    status="$(temporal DELETE "$api/$id?resourceVersion=$version")"
    case "$status" in
      200) echo "revoked $id" && continue ;;
      404) echo "gone $id" && continue ;;
    esac
  fi
  if [ "$status" = 000 ]; then
    echo "failed $id (no answer from Temporal Cloud)"
  else
    echo "failed $id (HTTP $status)"
  fi
  left=$((left + 1))
done
[ "$left" -eq 0 ]

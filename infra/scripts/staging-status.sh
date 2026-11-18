#!/usr/bin/env bash
# Prints whether staging is up, from its Terraform state in <bucket> (the staging state bucket):
#   down                  the state holds no managed resources
#   up <expires>          a session runs until <expires>
#   expired <expires>     its time is up (or unknown: no expiry anywhere, or an unreadable one)
# The expiry is the host's sereno:expires-at tag, or the open session's in the ledger while the host is
# not tagged yet. Exits 2 on any read error, so a failure never reads as "down".
# NOW=YYYY-MM-DDTHH:MM:SSZ replaces the current time.
# Usage: staging-status.sh <bucket>
set -euo pipefail

iso='^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'

[ $# -eq 1 ] || { echo "usage: $(basename "$0") <bucket>" >&2; exit 2; }
bucket="$1"
now="${NOW:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}"
[[ "$now" =~ $iso ]] || { echo "NOW must be YYYY-MM-DDTHH:MM:SSZ" >&2; exit 2; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if ! aws s3api get-object --bucket "$bucket" --key staging.tfstate "$work/state.json" >/dev/null 2>"$work/error"; then
  grep -q NoSuchKey "$work/error" || { cat "$work/error" >&2; exit 2; }
  echo down
  exit 0
fi

managed="$(jq '[.resources[] | select(.mode == "managed")] | length' "$work/state.json")" || exit 2
if [ "$managed" -eq 0 ]; then
  echo down
  exit 0
fi

expires=""
instance="$(jq -r '.resources[] | select(.mode == "managed" and .type == "aws_instance") | .instances[].attributes.id' "$work/state.json" | head -n 1)"
if [ -n "$instance" ]; then
  tags="$(aws ec2 describe-tags --filters "Name=resource-id,Values=$instance" Name=key,Values=sereno:expires-at --output json)" || exit 2
  expires="$(jq -r '.Tags[0].Value // empty' <<<"$tags")"
fi
if [ -z "$expires" ]; then
  expires="$("$(dirname "$0")/staging-ledger.sh" expires "$bucket")" || exit 2
fi

# Same fixed-width UTC format on both sides, so the strings compare as times.
if ! [[ "$expires" =~ $iso ]]; then
  echo "expired unknown"
elif [[ "$expires" > "$now" ]]; then
  echo "up $expires"
else
  echo "expired $expires"
fi

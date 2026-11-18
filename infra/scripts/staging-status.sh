#!/usr/bin/env bash
# Prints whether staging is up, from its Terraform state in <bucket> (the staging state bucket):
#   down                  the state holds no managed resources
#   abandoned <expires>   none either, but the ledger's open session expired: an up that failed before
#                         creating anything (before its expiry it may be an up still applying)
#   up <expires>          a session runs until <expires>
#   expired <expires>     its time is up (or unknown: no expiry anywhere, or only unreadable ones)
# The expiry is the later of the host's sereno:expires-at tag and the ledger's open session: an up opens
# its session before the apply and tags the host after it, so meanwhile the host may still carry the
# previous session's tag. Exits 2 on any read error, so a failure never reads as "down".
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
  echo '{"resources": []}' >"$work/state.json"
fi

ledger="$("$(dirname "$0")/staging-ledger.sh" expires "$bucket")" || exit 2

# Same fixed-width UTC format everywhere, so the strings compare as times.
managed="$(jq '[.resources[] | select(.mode == "managed")] | length' "$work/state.json")" || exit 2
if [ "$managed" -eq 0 ]; then
  if [[ "$ledger" =~ $iso ]] && ! [[ "$ledger" > "$now" ]]; then
    echo "abandoned $ledger"
  else
    echo down
  fi
  exit 0
fi

tag=""
instance="$(jq -r '.resources[] | select(.mode == "managed" and .type == "aws_instance") | .instances[].attributes.id' "$work/state.json" | head -n 1)"
if [ -n "$instance" ]; then
  tags="$(aws ec2 describe-tags --filters "Name=resource-id,Values=$instance" Name=key,Values=sereno:expires-at --output json)" || exit 2
  tag="$(jq -r '.Tags[0].Value // empty' <<<"$tags")"
fi

expires=""
for candidate in "$tag" "$ledger"; do
  if [[ "$candidate" =~ $iso ]] && [[ "$candidate" > "$expires" ]]; then expires="$candidate"; fi
done

if [ -z "$expires" ]; then
  echo "expired unknown"
elif [[ "$expires" > "$now" ]]; then
  echo "up $expires"
else
  echo "expired $expires"
fi

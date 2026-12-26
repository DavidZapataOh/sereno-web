#!/usr/bin/env bash
# Reads and updates staging's session ledger, s3://<state-bucket>/staging/ledger.jsonl: one JSON object
# per session, {"up": "<iso>", "down": "<iso>" | null, "expires": "<iso>", "reason"?: "<text>"}.
#   show <bucket>                    prints the ledger (nothing if it does not exist yet)
#   open <bucket> <hours> [reason]   closes any open session, opens one that expires in <hours> (1-8)
#                                    and prints its expiry
#   close <bucket> [at]              closes the open session now, or at <at> (an abandoned session ends
#                                    at its expiry)
#   expires <bucket>                 prints the open session's expiry, or nothing
# Every rewrite is conditional on the version it read (S3 If-Match / If-None-Match), so concurrent
# runs never overwrite each other's lines. Exits 2 on bad arguments, on a ledger that is not JSON
# lines, and on S3 errors. NOW=YYYY-MM-DDTHH:MM:SSZ replaces the current time.
set -euo pipefail

key=staging/ledger.jsonl

usage() { echo "usage: $(basename "$0") show|expires <bucket> | close <bucket> [at] | open <bucket> <hours> [reason]" >&2; exit 2; }

[ $# -ge 2 ] || usage
command="$1" bucket="$2"
shift 2
case "$command" in
  show | expires) [ $# -eq 0 ] || usage ;;
  close)
    [ $# -le 1 ] || usage
    at="${1:-}"
    ;;
  open)
    { [ $# -eq 1 ] || [ $# -eq 2 ]; } && [[ "$1" =~ ^[1-8]$ ]] || usage
    hours="$1" reason="${2:-}"
    ;;
  *) usage ;;
esac
iso='^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'
now="${NOW:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}"
[[ "$now" =~ $iso ]] || usage
[ -z "${at:-}" ] || [[ "$at" =~ $iso ]] || usage

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Downloads the ledger to $work/ledger.jsonl and sets etag, empty when there is no ledger yet.
read_ledger() {
  local meta
  if meta="$(aws s3api get-object --bucket "$bucket" --key "$key" "$work/ledger.jsonl" 2>"$work/error")"; then
    etag="$(jq -r .ETag <<<"$meta")"
  elif grep -q NoSuchKey "$work/error"; then
    : >"$work/ledger.jsonl"
    etag=""
  else
    cat "$work/error" >&2
    exit 2
  fi
  jq -e -s 'all(type == "object" and has("up"))' "$work/ledger.jsonl" >/dev/null \
    || { echo "s3://$bucket/$key is not a ledger of sessions; fix it by hand" >&2; exit 2; }
}

# Writes $work/next.jsonl over the version read; returns 1 when another run changed it in between.
write_ledger() {
  local condition=(--if-none-match '*')
  [ -z "$etag" ] || condition=(--if-match "$etag")
  if aws s3api put-object --bucket "$bucket" --key "$key" --body "$work/next.jsonl" "${condition[@]}" \
    >/dev/null 2>"$work/error"; then
    return 0
  fi
  grep -q -E 'PreconditionFailed|ConditionalRequestConflict' "$work/error" && return 1
  cat "$work/error" >&2
  exit 2
}

# shellcheck disable=SC2016 # jq variables, not shell ones
close_open='if .down == null then .down = $now else . end'

# Applies the jq filter to every session, appends <line> if given, and writes the result if it changed.
update() {
  local filter="$1" line="${2:-}"
  for _ in 1 2 3 4 5; do
    read_ledger
    { jq -c --arg now "$now" "$filter" "$work/ledger.jsonl"; [ -z "$line" ] || echo "$line"; } >"$work/next.jsonl"
    if cmp -s "$work/ledger.jsonl" "$work/next.jsonl"; then return 0; fi
    if write_ledger; then return 0; fi
  done
  echo "s3://$bucket/$key kept changing under this run; try again" >&2
  exit 2
}

case "$command" in
  show)
    read_ledger
    cat "$work/ledger.jsonl"
    ;;
  open)
    # shellcheck disable=SC2016 # jq variables, not shell ones
    session="$(jq -cn --arg now "$now" --argjson hours "$hours" --arg reason "$reason" \
      '{up: $now, down: null, expires: ($now | fromdateiso8601 + $hours * 3600 | todate)}
       + (if $reason == "" then {} else {reason: $reason} end)')"
    update "$close_open" "$session"
    jq -r .expires <<<"$session"
    ;;
  close)
    [ -z "$at" ] || now="$at"
    update "$close_open"
    ;;
  expires)
    read_ledger
    jq -r 'select(.down == null) | .expires // empty' "$work/ledger.jsonl" | tail -n 1
    ;;
esac

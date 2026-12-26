#!/usr/bin/env bash
# Lists the manual secrets that need a new value soon, read from `aws secretsmanager list-secrets`
# on stdin. Their operator tags them expires-at=YYYY-MM-DD, or expires-at=never when the credential
# does not expire; a date within <days> days (or past), a value that is not a date, or no tag at
# all is listed. Secrets with rotation enabled renew themselves and are skipped.
# Prints "<name> <expires-at|missing>" per secret; exits 1 if any is listed, 0 if none, 2 on bad
# input. NOW=YYYY-MM-DD replaces today's UTC date.
# Usage: expiring-secrets.sh <days> < list-secrets.json
set -euo pipefail

[ $# -eq 1 ] && [[ "$1" =~ ^[0-9]+$ ]] || { echo "usage: $(basename "$0") <days> < list-secrets.json" >&2; exit 2; }

# `input` fails on empty input and the type check on anything but list-secrets output, so a failed
# CLI call exits 2 instead of passing for "nothing expires".
# shellcheck disable=SC2016 # jq variables, not shell ones
filter='
  def day: if test("^[0-9]{4}-[0-9]{2}-[0-9]{2}$") then strptime("%Y-%m-%d") | mktime else error("not a date: \(.)") end;
  (($now | day) + $days * 86400) as $limit
  | input
  | if type == "object" and (.SecretList | type) == "array" then . else error("not the output of list-secrets") end
  | .SecretList[]
  | select(.RotationEnabled != true)
  | ((.Tags // []) | map(select(.Key == "expires-at") | .Value) | .[0]) as $expires
  | if $expires == null then "\(.Name) missing"
    elif $expires == "never" then empty
    elif (try ($expires | day) catch null) as $at | $at != null and $at > $limit then empty
    else "\(.Name) \($expires)"
    end'

expiring="$(jq -rn --arg now "${NOW:-$(date -u +%F)}" --argjson days "$1" "$filter")" || exit 2

if [ -n "$expiring" ]; then
  printf '%s\n' "$expiring"
  exit 1
fi

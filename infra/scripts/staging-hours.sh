#!/usr/bin/env bash
# Prints the staging hours used in <month> (YYYY-MM, UTC) according to the session ledger, one JSON
# object per line: {"up": "<iso>", "down": "<iso>" | null}. A session counts only the part that falls
# inside the month, and an open one (down null) counts until now. Exits 1 when the hours used plus
# [requested-hours] pass the monthly budget of 40, 0 otherwise, and 2 on bad input.
# NOW=YYYY-MM-DDTHH:MM:SSZ replaces the current time.
# Usage: staging-hours.sh <ledger.jsonl> <month> [requested-hours]
set -euo pipefail

budget=40

usage() { echo "usage: $(basename "$0") <ledger.jsonl> <YYYY-MM> [requested-hours]" >&2; exit 2; }

[ $# -eq 2 ] || [ $# -eq 3 ] || usage
ledger="$1" month="$2" requested="${3:-0}"
[[ "$month" =~ ^[0-9]{4}-(0[1-9]|1[0-2])$ ]] || usage
[[ "$requested" =~ ^[0-9]+$ ]] || usage
[ -f "$ledger" ] || { echo "no ledger at $ledger" >&2; exit 2; }

# shellcheck disable=SC2016 # jq variables, not shell ones
filter='
  def time: if type == "string" and test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
    then fromdateiso8601 else error("not an ISO 8601 UTC time: \(.)") end;
  def pad: tostring | if length == 1 then "0" + . else . end;
  ($month | split("-") | map(tonumber)) as [$y, $m]
  | ("\($month)-01T00:00:00Z" | time) as $start
  | ((if $m == 12 then "\($y + 1)-01" else "\($y)-\($m + 1 | pad)" end) + "-01T00:00:00Z" | time) as $end
  | ($now | time) as $now
  | [inputs
      | if type == "object" and has("up") then . else error("not a session: \(.)") end
      | (.up | time) as $up
      | (if .down == null then $now else .down | time end) as $down
      | ([$down, $end] | min) - ([$up, $start] | max)
      | if . > 0 then . else 0 end]
  | (add // 0) / 3600 * 100 | round / 100
  | "\(.) \(. + $requested > $budget)"'

result="$(jq -rn --arg month "$month" --arg now "${NOW:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}" \
  --argjson requested "$requested" --argjson budget "$budget" "$filter" <"$ledger")" || exit 2

echo "${result% *}"
[ "${result#* }" = false ]

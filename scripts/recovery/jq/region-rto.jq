# The verdict of a regional recovery drill, over the timeline region-drill.sh records: region_lost_at (when the
# primary region counts as lost), serving_at (the first 200 from /readyz on the recovery host through the
# environment's hostname, or null), and recovery_point_created_at (when the restored copy was taken). Times are
# ISO 8601 UTC with a Z.
# Optional argument (--argjson): budget_seconds, the RTO budget (14400, 4 hours).
# Outputs {passed, rto_seconds, budget_seconds, rpo_seconds, failures, timeline} when the drill passes; when it
# fails, halts with that same report on stderr and exit status 1.

def seconds: if type == "string" then sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601 else null end;

($ARGS.named.budget_seconds // 14400 | tonumber) as $budget
| (.region_lost_at | seconds) as $lost
| (.serving_at | seconds) as $serving
| (.recovery_point_created_at | seconds) as $taken
| (if $lost != null and $serving != null then $serving - $lost else null end) as $rto
| [
    if $lost == null then "the drill recorded no moment the region was lost"
    elif $serving == null then "the API never answered from the recovery region"
    elif $rto < 0 then "the API answered before the region was lost: the timeline is wrong"
    elif $rto > $budget then "recovered in \($rto) s, more than \($budget) s"
    else empty end
  ] as $failures
| {
    passed: ($failures == []),
    rto_seconds: (if $rto != null and $rto >= 0 then $rto else null end),
    budget_seconds: $budget,
    rpo_seconds: (if $lost != null and $taken != null then $lost - $taken else null end),
    failures: $failures,
    timeline: .
  }
| if .passed then . else halt_error(1) end

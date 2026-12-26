# The verdict of a migration drill, over what migration-drill.sh records:
#   baseline, load  oha's JSON output for the first minute and for the rest of the load (null when missing);
#   during_migrations
#                   the latency in seconds of every answer in flight while the migrations ran (null when missing);
#   pgbench         migration-drill-host.sh's pgbench output, ending in "pgbench exited <status>" (null when missing);
#   migrations      {exit, started, finished}: how the migrations ended, and when, in epoch seconds;
#   times           {started, load_finished, pgbench_finished}, in epoch seconds.
# Optional arguments (--argjson): p99_factor (2), slowest_ms_max (1000), writes_per_second_min (190, of the 200 pgbench paces itself to).
# The drill passes only when no response was a 5xx and every request got an answer, the p99 under load and the
# p99 while the migrations ran stay under p99_factor times the first minute's, no answer while they ran took
# slowest_ms_max or more (an absolute bound that a lone retransmission stays under; the first minute's slowest is
# recorded, not judged), pgbench exited 0 with transactions processed at writes_per_second_min or more, none
# failed, none over its one-second latency limit or skipped for it (what a lock on the table causes: /readyz never
# touches it) and no client aborted (pgbench counts an aborted client's transaction as neither), and the
# migrations succeeded before the load and pgbench ended, so they ran under both.
# Outputs {passed, failures, p99_ms, slowest_ms, p99_ratio, limits, responses, pgbench, migrations, times}.

def ms: if type == "number" then (. * 1000000 | round) / 1000 else null end;
def statuses: (.statusCodeDistribution // {}) | to_entries;
def no_answer: [(.errorDistribution // {}) | to_entries[].value] | add // 0;
def number($pattern): (capture($pattern) | .n | tonumber)? // null;
# The p99 as oha computes it: the value at index floor(0.99 n) of the sorted latencies.
def p99: if length == 0 then null else sort[length * 0.99 | floor] end;
def times_word($factor): if $factor == 2 then "twice" else "\($factor) times" end;

($ARGS.named.p99_factor // 2 | tonumber) as $factor
| ($ARGS.named.slowest_ms_max // 1000 | tonumber) as $slowest_ms_max
| ($ARGS.named.writes_per_second_min // 190 | tonumber) as $writes_per_second_min
| . as $in
| [.baseline, .load | select(type == "object")] as $runs
| ($runs | map(statuses) | add // [] | group_by(.key) | map({key: .[0].key, value: (map(.value) | add)}) | from_entries) as $by_status
| ([$by_status | to_entries[] | select((.key | tonumber) >= 500) | .value] | add // 0) as $errors_5xx
| ($runs | map(no_answer) | add // 0) as $no_answer
| ($runs | map(.errorDistribution // {}) | add // {}) as $errors
| (.baseline.latencyPercentiles.p99? // null) as $baseline_p99
| (.load.latencyPercentiles.p99? // null) as $load_p99
| (.baseline.summary.slowest? // null) as $baseline_slowest
| (.during_migrations | if type == "array" then . else null end) as $window
| ($window | if . == null then null else p99 end) as $window_p99
| ($window | if . == null then null else max end) as $window_slowest
| (if $baseline_p99 != null and $load_p99 != null and $baseline_p99 > 0
   then ($load_p99 / $baseline_p99 * 1000 | round) / 1000 else null end) as $ratio
| (.pgbench // "") as $text
| {
    exit: ($text | number("pgbench exited (?<n>[0-9]+)\n?$")),
    processed: ($text | number("number of transactions actually processed: (?<n>[0-9]+)")),
    failed: ($text | number("number of failed transactions: (?<n>[0-9]+)")),
    late: (($text | number("number of transactions skipped: (?<n>[0-9]+)")) as $skipped
      | ($text | number("ms latency limit: (?<n>[0-9]+)/")) as $over
      | if $skipped == null or $over == null then null else $skipped + $over end),
    aborted: (if $text == "" then null else [$text | scan("client [0-9]+ script [0-9]+ aborted")] | length end),
    tps: ($text | number("tps = (?<n>[0-9.]+)"))
  } as $pgbench
| (.migrations // {}) as $migrations
| [
    if .baseline == null then "oha gave no result for the first minute" else empty end,
    if .load == null then "oha gave no result under load" else empty end,
    if $errors_5xx > 0 then "\($errors_5xx) responses were 5xx" else empty end,
    if $no_answer > 0 then "\($no_answer) requests got no answer: \($errors | tojson)" else empty end,
    if .baseline != null and $baseline_p99 == null then "the first minute has no p99" else empty end,
    if .load != null and $load_p99 == null then "the load has no p99" else empty end,
    if $baseline_p99 != null and $load_p99 != null and $load_p99 >= $factor * $baseline_p99
    then "p99 under load \($load_p99 | ms) ms, not under \(times_word($factor)) the first minute's \($baseline_p99 | ms) ms"
    else empty end,
    if $window == null then "no latency was recorded while the migrations ran"
    elif $window == [] then "no request was answered while the migrations ran"
    else
      (if $baseline_p99 != null and $window_p99 >= $factor * $baseline_p99
       then "p99 while the migrations ran \($window_p99 | ms) ms, not under \(times_word($factor)) the first minute's \($baseline_p99 | ms) ms"
       else empty end),
      (if ($window_slowest | ms) >= $slowest_ms_max
       then "slowest answer while the migrations ran \($window_slowest | ms) ms, not under \($slowest_ms_max) ms"
       else empty end)
    end,
    if $pgbench.exit == null then "pgbench gave no exit status"
    elif $pgbench.exit != 0 or ($pgbench.aborted // 0) > 0
    then "pgbench exited \($pgbench.exit) with \($pgbench.aborted // 0) clients aborted"
    elif $pgbench.failed != 0 then "pgbench had \($pgbench.failed // "an unknown number of") failed transactions"
    elif ($pgbench.processed // 0) == 0 then "pgbench processed no transaction"
    elif $pgbench.late == null then "pgbench did not count its late transactions"
    elif $pgbench.late > 0 then "\($pgbench.late) of pgbench's transactions took over a second or were skipped for it"
    elif ($pgbench.tps // 0) < $writes_per_second_min
    then "pgbench wrote \($pgbench.tps // 0) transactions a second, not at least \($writes_per_second_min)"
    else empty end,
    if $migrations.exit != 0 then "the migrations failed (exit \($migrations.exit))"
    elif ($migrations.finished | type) != "number" then "the migrations recorded no end"
    elif $migrations.finished > ($in.times.load_finished // 0)
    then "the migrations ended \($migrations.finished - $in.times.load_finished) s after the load: they did not run under it"
    elif $migrations.finished > ($in.times.pgbench_finished // 0)
    then "the migrations ended \($migrations.finished - $in.times.pgbench_finished) s after pgbench: they did not run under it"
    else empty end
  ] as $failures
| {
    passed: ($failures == []),
    failures: $failures,
    p99_ms: {baseline: ($baseline_p99 | ms), load: ($load_p99 | ms), migrations: ($window_p99 | ms)},
    slowest_ms: {baseline: ($baseline_slowest | ms), load: (.load.summary.slowest? // null | ms), migrations: ($window_slowest | ms)},
    p99_ratio: $ratio,
    limits: {p99_factor: $factor, slowest_ms_max: $slowest_ms_max},
    responses: {total: (([$by_status[]] | add // 0) + $no_answer), by_status: $by_status, errors_5xx: $errors_5xx, no_answer: $no_answer,
      during_migrations: ($window | if . == null then null else length end)},
    pgbench: $pgbench,
    migrations: ($migrations + {seconds: (if ($migrations.finished | type) == "number" and ($migrations.started | type) == "number"
      then $migrations.finished - $migrations.started else null end)}),
    times: .times
  }

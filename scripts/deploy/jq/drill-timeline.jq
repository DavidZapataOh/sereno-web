# The verdict of a rollback drill, over {canary, errors_5xx}: canary is canary-on-host.sh's result for the
# faulty release, errors_5xx errors-window.jq's reading of Caddy's access log over the drill ({count, first,
# last}, or null when it could not be read).
# Optional arguments (--argjson): max_rollback_seconds (720) and max_error_seconds (600).
# The drill passes only when the canary ROLLED_BACK the release within max_rollback_seconds of first giving it
# traffic, the access log shows its 5xx (so it did serve), and users got 5xx for at most max_error_seconds,
# from the first to the last. Outputs {passed, status, rollback_seconds, error_seconds, errors_5xx, limits,
# failures, canary}.

($ARGS.named.max_rollback_seconds // 720 | tonumber) as $max_rollback
| ($ARGS.named.max_error_seconds // 600 | tonumber) as $max_error
| (.canary // {}) as $canary
| .errors_5xx as $errors
| (if ($errors | type) == "object" and ($errors.count // 0) > 0
   then (($errors.last - $errors.first) * 1000 | round) / 1000
   else null end) as $error_seconds
| [
    if $canary.status == "PROMOTED" then "the faulty release was promoted"
    elif $canary.status != "ROLLED_BACK" then "the canary ended \($canary.status // "without a result"), not ROLLED_BACK"
    elif ($canary.rollback_seconds | type) != "number" then "the canary rolled back without saying when"
    elif $canary.rollback_seconds > $max_rollback then "rolled back after \($canary.rollback_seconds) s, more than \($max_rollback) s"
    else empty end,
    if ($errors | type) != "object" then "the access log could not be read"
    elif ($errors.count // 0) == 0 then "the access log shows no 5xx: the faulty release never served"
    elif $error_seconds > $max_error then "users got 5xx for \($error_seconds) s, more than \($max_error) s"
    else empty end
  ] as $failures
| {
    passed: ($failures == []),
    status: $canary.status,
    rollback_seconds: $canary.rollback_seconds,
    error_seconds: $error_seconds,
    errors_5xx: (if ($errors | type) == "object" then $errors.count else null end),
    limits: {rollback_seconds: $max_rollback, error_seconds: $max_error},
    failures: $failures,
    canary: $canary
  }

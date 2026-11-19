# Decides whether rollback-web.sh rolls the web's production back. Inputs, in order: the project as GET
# /v9/projects/{id}?rollbackInfo=true returns it, and its READY production rollback candidates (GET
# /v7/deployments). Arguments (--argjson): now and fired, epoch seconds (fired null when the alert's start is
# unknown, then the burn is taken to start now). Vercel's timestamps are milliseconds.
# Outputs {action, reason, from, to}: action "rollback" (from the deployment serving to the one it replaced),
# "none" (production stays as it is) or "fail" (it should roll back but cannot); from and to are {id, url}.
# Production is rolled back only when the deployment it serves went live inside the burn window: the 6 hours
# before the burn started (the longest fast-burn window) and not after it. The alert repeats every 4 hours while
# it fires, so nothing happens while production is already rolled back (auto-assignment stays off until a person
# promotes a deployment) or while a rollback or promotion runs (stale after 3 minutes,
# https://vercel.com/docs/instant-rollback#rollbacks-and-promotions-run-one-at-a-time).
def seconds: . / 1000 | floor;
def deployment: {id: (.id // .uid), url: (if .url then "https://\(.url)" else null end)};
def none($reason): {action: "none", reason: $reason};

input as $project
| input as $deployments
| (6 * 3600) as $window
| ($fired // $now) as $burn_start
| $project.targets.production as $current
| $project.lastAliasRequest as $last
| ($last != null and $last.toDeploymentId == $current.id and $last.jobStatus == "succeeded") as $last_made_current
| if $current == null then none("the project has no production deployment")
  elif $last != null and ($last.jobStatus | IN("pending", "in-progress")) and ($last.requestedAt | seconds) >= $now - 180 then
    none("a \($last.type) of production is still running")
  elif $last != null and $last.type == "rollback" and $last.jobStatus == "succeeded" then
    none("production is already rolled back to \($last.toDeploymentId) and stays there until a deployment is promoted")
  else
    (if $last_made_current and $last.type == "promote" then $last.requestedAt
     elif ($current.aliasAssigned | type) == "number" then $current.aliasAssigned
     else $current.readyAt // $current.createdAt end | seconds) as $live_since
    | ($current | deployment) as $from
    | if $live_since > $burn_start then
        none("\($current.id) went live at \($live_since | todate), after the burn started at \($burn_start | todate), so it did not cause it") + {from: $from}
      elif $live_since < $burn_start - $window then
        none("\($current.id) has served since \($live_since | todate), before the burn window (the 6 hours before \($burn_start | todate))") + {from: $from}
      else
        [$deployments.deployments[] | select(.readyState == "READY" and .isRollbackCandidate != false and .uid != $current.id)] as $candidates
        # A promotion records what it replaced; otherwise the newest deployment created before the one serving.
        | (if $last_made_current and $last.type == "promote" then [$candidates[] | select(.uid == $last.fromDeploymentId)][0]
           else null end
           // ([$candidates[] | select(.created < $current.createdAt)] | max_by(.created))) as $target
        | if $target == null then
            {action: "fail", reason: "no earlier production deployment can be rolled back to", from: $from}
          else
            {action: "rollback", reason: "\($current.id) went live at \($live_since | todate), inside the burn window", from: $from, to: ($target | deployment)}
          end
      end
  end

# The worker rollout's watch over Grafana's rules (GET /api/prometheus/grafana/api/v1/rules). Arguments: env,
# the environment (label sereno_env), and build, the Build ID being rolled out. worker-activity-failure-rate
# groups by service_version, the worker's build, so only that build's alert instance counts: another build's
# failures say nothing about this one. Outputs true when the environment's rule exists, is not paused, its
# health is ok or nodata, and the build's instance, if any, is Normal or NoData. Anything else, or a response
# that is not a rules list, halts with the reason on stderr.
if .status != "success" then "Grafana did not return its rules: \(.error // .status)\n" | halt_error(1) end
| "worker-activity-failure-rate" as $name
| [.data.groups[].rules[] | select(.name == $name and .labels.sereno_env == $env)] as $found
| [
    if $found == [] then "\($name): no such rule in \($env)"
    else
      $found[]
      | if .isPaused == true then "\($name): paused"
        elif (.health | IN("ok", "nodata") | not) then "\($name): health \(.health)\(if .lastError then " (\(.lastError))" else "" end)"
        else
          .alerts[]?
          | select(.labels.service_version == $build)
          | select((.state // "" | ascii_downcase | startswith("normal") or startswith("nodata")) | not)
          | "\($name): build \($build) is \(.state) (\(.value // "no value"))"
        end
    end
  ]
| if . == [] then true else map(. + "\n") | add | halt_error(1) end

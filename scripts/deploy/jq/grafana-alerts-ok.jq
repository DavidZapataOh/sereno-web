# The deploy gate over Grafana's rules (GET /api/prometheus/grafana/api/v1/rules). Arguments: rules, a JSON
# array of rule names, and env, the environment (label sereno_env: each environment has rules by the same
# names). Outputs true only if each named rule of the environment exists, is not paused and is Normal: state
# inactive, health ok or nodata (the rules map no data to Normal). Firing, pending, recovering, an evaluation
# error, a paused or missing rule, or a response that is not a rules list halt with the reasons on stderr.
if .status != "success" then "Grafana did not return its rules: \(.error // .status)\n" | halt_error(1) end
| [.data.groups[].rules[] | select(.labels.sereno_env == $env)] as $rules_of_env
| [
    $rules[] as $name
    | [$rules_of_env[] | select(.name == $name)] as $found
    | if $found == [] then "\($name): no such rule in \($env)"
      else
        $found[]
        | select(.isPaused == true or ((.state // "" | ascii_downcase) | IN("inactive", "normal") | not) or (.health | IN("ok", "nodata") | not))
        | "\($name): state \(.state), health \(.health)\(if .isPaused == true then ", paused" else "" end)"
      end
  ]
| if . == [] then true else map(. + "\n") | add | halt_error(1) end

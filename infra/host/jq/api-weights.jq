# The API's upstream weights in Caddy's config (GET /config/ on the admin socket, or caddy adapt), as
# {"8081": weight, "8082": weight}. An error unless one weighted reverse_proxy serves exactly 127.0.0.1:8081
# and 127.0.0.1:8082.
def api_weights:
  [.. | objects | select(.handler? == "reverse_proxy" and ((.upstreams // []) | map(.dial)) == ["127.0.0.1:8081", "127.0.0.1:8082"])]
  | if length != 1 then error("expected one reverse_proxy to 127.0.0.1:8081 and 127.0.0.1:8082, found \(length)") end
  | .[0].load_balancing.selection_policy
  | if .policy != "weighted_round_robin" then error("the API's upstreams are not weighted") end
  | {"8081": .weights[0], "8082": .weights[1]};

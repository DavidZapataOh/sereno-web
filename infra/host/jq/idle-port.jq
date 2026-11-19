# The API port that takes the next release: in Caddy's config (GET /config/ on the admin socket, or caddy
# adapt), the one of 8081 and 8082 whose weight is 0 while the other serves. Fails while traffic is split.
[.. | objects | select(.handler? == "reverse_proxy" and ((.upstreams // []) | map(.dial)) == ["127.0.0.1:8081", "127.0.0.1:8082"])]
| if length != 1 then error("expected one reverse_proxy to 127.0.0.1:8081 and 127.0.0.1:8082, found \(length)") end
| .[0]
| if .load_balancing.selection_policy.policy != "weighted_round_robin" then error("the API's upstreams are not weighted") end
| [.upstreams, .load_balancing.selection_policy.weights] | transpose
| if (map(.[1]) | sort) != [0, 100] then error("no idle port: the weights are \(map(.[1]))") end
| map(select(.[1] == 0))[0][0].dial | split(":")[1]

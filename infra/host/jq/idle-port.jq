# The API port that takes the next release: in Caddy's config, the one of 8081 and 8082 whose weight is 0
# while the other serves. Fails while traffic is split or nothing serves.
include "api-weights" {search: "./"};

api_weights
| if ([.[]] | sort) != [0, 100] then error("no idle port: the weights are \(.)") end
| to_entries | map(select(.value == 0))[0].key

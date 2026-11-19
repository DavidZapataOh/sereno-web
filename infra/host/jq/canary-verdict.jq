# The canary's verdict over Caddy's access log, read with -s: JSON entries that each carry the upstream that
# served the request (log_append upstream), its status and its duration in seconds. An entry with
# "stream": true (a text/event-stream response, which lasts as long as its stream) counts for the error rate
# but not for the latency.
# Arguments: new and old, the upstreams' host:port; optional min_requests (20) and p99_floor_ms (50).
# ROLLBACK when more than 1 % of the new release's requests got a 5xx, or its p99 exceeds twice the old
# release's and the floor; INSUFFICIENT_TRAFFIC when it served fewer than min_requests and no 5xx (one 5xx
# in little traffic is already a signal, so then it decides); PROMOTE otherwise.

# Nearest-rank percentile.
def p99: if length == 0 then null else sort | .[(length * 0.99 | ceil) - 1] end;

def stats($upstream):
  [.[] | select(.upstream == $upstream)] as $served
  | ($served | length) as $requests
  | {
      requests: $requests,
      error_rate: (if $requests == 0 then null else ([$served[] | select(.status >= 500)] | length) / $requests end),
      p99_ms: ([$served[] | select(.stream != true) | .duration * 1000] | p99)
    };

($ARGS.named.min_requests // 20 | tonumber) as $min_requests
| ($ARGS.named.p99_floor_ms // 50 | tonumber) as $floor
| stats($new) as $n
| stats($old) as $o
| ([2 * ($o.p99_ms // 0), $floor] | max) as $limit
| if $n.requests < $min_requests and ($n.error_rate // 0) == 0 then
    {verdict: "INSUFFICIENT_TRAFFIC", reason: "\($n.requests) requests on the new release, fewer than \($min_requests), and no 5xx"}
  elif $n.error_rate > 0.01 then
    {verdict: "ROLLBACK", reason: "\($n.error_rate * 100) % of the new release's requests got a 5xx, more than 1 %"}
  elif $n.p99_ms > $limit then
    {verdict: "ROLLBACK", reason: "the new release's p99 is \($n.p99_ms) ms, above \($limit) ms (twice the old release's, at least \($floor) ms)"}
  else
    {verdict: "PROMOTE", reason: "\($n.requests) requests on the new release, 5xx and p99 within limits"}
  end
| {verdict, new: $n, old: $o, reason}

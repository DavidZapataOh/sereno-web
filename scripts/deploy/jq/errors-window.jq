# The 5xx in Caddy's access log (read raw, with -nR) between from and to (Unix seconds, --argjson), every
# upstream's and those with none: {count, first, last}, first and last their times (null without any).
# Lines that are not access entries, or that Caddy is still writing, are skipped. canary-drill.sh sends this
# filter to the host inline, so it holds no single quote.
[
  inputs
  | fromjson?
  | objects
  | select((.status | type) == "number" and .status >= 500 and (.ts | type) == "number" and .ts >= $from and .ts <= $to)
  | .ts
]
| {count: length, first: min, last: max}

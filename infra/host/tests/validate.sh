#!/usr/bin/env bash
# Validates the host's static files with the programs that load them: the Caddyfile with the
# pinned Caddy release, and the systemd units with systemd on Amazon Linux 2023.
set -euo pipefail
cd "$(dirname "$0")/../../.."

host="infra/host"
# The version the module installs, so the check and the server never drift apart.
caddy_version="$(awk '/variable "caddy_version"/{f=1} f && /default/{gsub(/"/, "", $3); print $3; exit}' infra/modules/host/variables.tf)"
[[ "$caddy_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "caddy_version not found in infra/modules/host/variables.tf" >&2; exit 1; }
# Same base image as infra/build/al2023.Dockerfile.
al2023="public.ecr.aws/amazonlinux/amazonlinux:2023.12.20261102.0@sha256:381352c430f36d8aa6b8b670de06e7e4e5642fe0cb9dbd463bb8d1e79aefc0c7"

# HTTP-01 needs port 80, which the security group keeps closed (ADR 0011).
grep -q disable_http_challenge "$host/Caddyfile"
# The admin socket's directory is Caddy's alone.
grep -qx 'RuntimeDirectory=caddy' "$host/caddy.service"
grep -qx 'RuntimeDirectoryMode=0700' "$host/caddy.service"

caddy() {
  docker run --rm --platform linux/arm64 \
    -e ACME_EMAIL=accounts@sereno.finance \
    -e API_DOMAIN=api.staging.sereno.finance \
    -e AUTH_DOMAIN=auth.staging.sereno.finance \
    -e MCP_DOMAIN=mcp.staging.sereno.finance \
    -e OTEL_DOMAIN=otel.staging.sereno.finance \
    -v "$PWD/$host/Caddyfile:/etc/caddy/Caddyfile:ro" \
    "caddy:$caddy_version" caddy "$@" --adapter caddyfile --config /etc/caddy/Caddyfile
}

# validate adapts and provisions every module, so a weight of zero or an unknown directive fails
# here; a deprecation warning fails too, before the next release turns it into an error.
log="$(caddy validate 2>&1)" || { echo "$log" >&2; exit 1; }
if grep '"level":"warn"' <<<"$log" >&2; then exit 1; fi

# The canary relies on these two loading as written: all traffic on 8081, none on 8082, and the
# chosen upstream in every access log entry.
adapted="$(caddy adapt 2>/dev/null)"
jq -e '[.. | objects | select(.handler? == "reverse_proxy" and any(.upstreams[]; .dial == "127.0.0.1:8081"))]
  | length == 1
  and .[0].load_balancing.selection_policy == {policy: "weighted_round_robin", weights: [100, 0]}
  and ([.[0].upstreams[].dial] == ["127.0.0.1:8081", "127.0.0.1:8082"])' <<<"$adapted" >/dev/null
# The web's traces: only POST /v1/traces reaches the Collector's OTLP/HTTP receiver, which checks the
# bearer token; anything else on the otel host answers 404 without leaving Caddy.
otel="$(jq -c '[.apps.http.servers[].routes[] | select(any(.match[]?.host[]?; . == "otel.staging.sereno.finance"))]' <<<"$adapted")"
jq -e 'length == 1 and (.[0].match[0].host == ["otel.staging.sereno.finance"])' <<<"$otel" >/dev/null
jq -e '[.. | objects | select(.handler? == "reverse_proxy")]
  | length == 1 and ([.[0].upstreams[].dial] == ["127.0.0.1:4318"])' <<<"$otel" >/dev/null
# Caddy adapts the two handle blocks to mutually exclusive routes of one group: the matched one proxies
# and the unmatched fallback answers 404.
jq -e '[.[0].handle[0].routes[] | select(.group != null)
  | {match, handlers: [.. | objects | .handler? // empty]}]
  == [{match: [{method: ["POST"], path: ["/v1/traces"]}], handlers: ["subroute", "reverse_proxy"]},
      {match: null, handlers: ["subroute", "static_response"]}]' <<<"$otel" >/dev/null
jq -e '[.. | objects | select(.handler? == "static_response")] | map(.status_code) == [404]' <<<"$otel" >/dev/null
jq -e '[.apps.http.servers[].routes[] | select(any(.match[]?.host[]?; . == "api.staging.sereno.finance"))
  | [.. | objects | select(.handler? == "reverse_proxy") | .upstreams[].dial]] | flatten | all(. != "127.0.0.1:4318")' <<<"$adapted" >/dev/null
jq -e '[.. | objects | select(.handler? == "log_append")] | any(.key == "upstream" and .value == "{http.reverse_proxy.upstream.hostport}")' <<<"$adapted" >/dev/null
jq -e '[.. | objects | select(.module? == "acme")] | length > 0 and all(.challenges.http.disabled == true)' <<<"$adapted" >/dev/null
# Only 443 faces the network. The admin API is a unix socket in a directory only Caddy can open, so
# no other local process can rewrite the config; metrics are read-only on loopback for the Collector.
jq -e '.apps.http.servers | [.[] | select(.listen != ["127.0.0.1:2019"])]
  | length == 1 and .[0].listen == [":443"] and .[0].automatic_https.disable_redirects == true' <<<"$adapted" >/dev/null
jq -e '[.apps.http.servers[] | select(.listen == ["127.0.0.1:2019"]) | [.. | objects | .handler? // empty]]
  == [["subroute", "metrics"]]' <<<"$adapted" >/dev/null
jq -e '.admin.listen == "unix//run/caddy/admin.sock"' <<<"$adapted" >/dev/null
jq -e '.apps.http.metrics.per_host == true' <<<"$adapted" >/dev/null

# The Collector's limits (GOMEMLIMIT below MemoryMax, memory_limiter below GOMEMLIMIT) and the
# credentials file on tmpfs, owned by the service, removed when it stops.
grep -qx 'MemoryMax=320M' "$host/otelcol.service"
grep -qx 'Environment=GOMEMLIMIT=256MiB' "$host/otelcol.service"
grep -qx 'DynamicUser=yes' "$host/otelcol.service"
grep -qx 'RuntimeDirectory=otelcol' "$host/otelcol.service"
grep -qx 'RuntimeDirectoryMode=0700' "$host/otelcol.service"
grep -qx 'EnvironmentFile=-/run/otelcol/env' "$host/otelcol.service"

# systemd resolves the templates from an instance name and checks that every ExecStart exists.
docker run --rm --platform linux/arm64 -v "$PWD/$host:/host:ro" "$al2023" bash -euo pipefail -c '
  dnf install -y -q --setopt=install_weak_deps=False systemd >/dev/null
  install -m 0644 /host/caddy.service /host/sereno-api@.service /host/sereno-worker@.service \
    /host/sereno-expiry.service /host/sereno-expiry.timer /host/otelcol.service /etc/systemd/system/
  for bin in /usr/bin/caddy /opt/sereno/api/current/api /opt/sereno/worker/current/worker /usr/local/bin/sereno-expiry \
    /usr/bin/otelcol-contrib /usr/local/bin/otelcol-secrets; do
    install -D -m 0755 /dev/null "$bin"
  done
  install -d /etc/otelcol && : >/etc/otelcol/env
  out="$(systemd-analyze verify caddy.service sereno-api@8081.service sereno-worker@a.service \
    sereno-expiry.service sereno-expiry.timer otelcol.service 2>&1)" || { echo "$out" >&2; exit 1; }
  # verify exits 0 on warnings; any message about these units is a defect.
  if grep -E "(caddy|sereno-api@|sereno-worker@|sereno-expiry|otelcol)" <<<"$out" >&2; then exit 1; fi
  # The service sandbox, scored offline (0-100, lower is tighter): a dropped hardening directive fails.
  for unit in sereno-api@8081.service sereno-worker@a.service otelcol.service; do
    systemd-analyze security --offline=true --threshold=48 "$unit" >/dev/null 2>&1 \
      || { systemd-analyze security --offline=true "$unit" | tail -1 >&2; exit 1; }
  done
'

echo "host files valid (caddy $caddy_version, systemd on AL2023)"

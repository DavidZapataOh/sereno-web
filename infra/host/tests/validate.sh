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
# The API's weights come from weights.env, which systemd reads again for every start and reload.
grep -qx 'EnvironmentFile=/etc/caddy/weights.env' "$host/caddy.service"
grep -qx 'ExecReload=/usr/bin/caddy reload --config /etc/caddy/Caddyfile --force' "$host/caddy.service"

# caddy <weight of 8081> <weight of 8082> <command>: runs Caddy with the weights weights.env would hold.
caddy() {
  local w8081="$1" w8082="$2"
  shift 2
  docker run --rm --platform linux/arm64 \
    -e W8081="$w8081" -e W8082="$w8082" \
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
# Every weight a deploy writes: one port serving, the canary's split, and the other port serving.
for weights in "100 0" "90 10" "0 100"; do
  # shellcheck disable=SC2086
  log="$(caddy $weights validate 2>&1)" || { echo "$log" >&2; exit 1; }
  if grep '"level":"warn"' <<<"$log" >&2; then exit 1; fi
done

# The canary relies on these loading as written: the weights of weights.env and no other, traffic only to
# an instance whose /readyz answers 200, and the chosen upstream in every access log entry.
for weights in "100 0" "0 100"; do
  # shellcheck disable=SC2086
  jq -e --argjson weights "[${weights/ /,}]" '[.. | objects | select(.handler? == "reverse_proxy" and any(.upstreams[]; .dial == "127.0.0.1:8081"))]
    | length == 1
    and .[0].load_balancing.selection_policy == {policy: "weighted_round_robin", weights: $weights}
    and ([.[0].upstreams[].dial] == ["127.0.0.1:8081", "127.0.0.1:8082"])
    and .[0].health_checks.active.uri == "/readyz"
    and .[0].health_checks.active.fails == 3' <<<"$(caddy $weights adapt 2>/dev/null)" >/dev/null
done
adapted="$(caddy 100 0 adapt 2>/dev/null)"
# The canary finds the idle port in the live config, which has the same shape as adapt's output.
[ "$(jq -r -f "$host/jq/idle-port.jq" <<<"$adapted")" = 8082 ]
[ "$(jq -r -f "$host/jq/idle-port.jq" <<<"$(caddy 0 100 adapt 2>/dev/null)")" = 8081 ]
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
  == [{match: [{method: ["POST"], path: ["/v1/traces"]}], handlers: ["subroute", "request_body", "reverse_proxy"]},
      {match: null, handlers: ["subroute", "static_response"]}]' <<<"$otel" >/dev/null
jq -e '[.. | objects | select(.handler? == "static_response")] | map(.status_code) == [404]' <<<"$otel" >/dev/null
# The same body limit as the Collector's receiver (max_request_body_size), checked before proxying.
jq -e '[.. | objects | select(.handler? == "request_body")] | map(.max_size) == [5242880]' <<<"$otel" >/dev/null
grep -qx '        max_request_body_size: 5242880' infra/collector/collector.yaml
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

# The Collector's limits (GOMEMLIMIT below MemoryMax, memory_limiter below GOMEMLIMIT). It faces the
# internet, so it cannot reach instance metadata (the host role); otelcol-secrets.service reads its
# credentials onto tmpfs, removed when that unit stops, and backs off while they are missing.
grep -qx 'MemoryMax=320M' "$host/otelcol.service"
grep -qx 'Environment=GOMEMLIMIT=256MiB' "$host/otelcol.service"
grep -qx 'DynamicUser=yes' "$host/otelcol.service"
# Not scored offline, and possible only because Python runs in otelcol-secrets.service.
grep -qx 'MemoryDenyWriteExecute=yes' "$host/otelcol.service"
grep -qx 'IPAddressDeny=169.254.169.254/32 fd00:ec2::254/128' "$host/otelcol.service"
# otelcol-contrib 0.164.0 calls bpf(2) at start, outside @system-service: refused with EPERM, it runs;
# killed with SIGSYS (the default), it never starts.
grep -qx 'SystemCallErrorNumber=EPERM' "$host/otelcol.service"
grep -qx 'Requires=otelcol-secrets.service' "$host/otelcol.service"
grep -qx 'EnvironmentFile=/run/otelcol/env' "$host/otelcol.service"
# A rollback drill sets FAULT_5XX_RATIO in this optional file; release builds ignore the variable.
grep -qx 'EnvironmentFile=-/etc/sereno/drill.env' "$host/sereno-api@.service"
# Each instance runs the version its own link names, so a reboot starts what was serving.
grep -qx 'ExecStart=/opt/sereno/api/%i/api' "$host/sereno-api@.service"
grep -qx 'ExecStart=/opt/sereno/worker/%i/worker' "$host/sereno-worker@.service"
# The worst overlap, two API instances and two workers during deploys beside the Collector (320M) and
# Caddy, stays within the about 2.9 GiB the enclave's 4 GiB leaves the m7g.large.
grep -qx 'MemoryMax=512M' "$host/sereno-api@.service"
grep -qx 'MemoryMax=640M' "$host/sereno-worker@.service"
if grep -q '^IPAddressDeny' "$host/otelcol-secrets.service"; then echo "otelcol-secrets.service must reach instance metadata" >&2; exit 1; fi
grep -qx 'Before=otelcol.service' "$host/otelcol-secrets.service"
grep -qx 'RuntimeDirectory=otelcol' "$host/otelcol-secrets.service"
grep -qx 'RuntimeDirectoryMode=0700' "$host/otelcol-secrets.service"
grep -qx 'StartLimitBurst=6' "$host/otelcol-secrets.service"
# AL2023 resolves no DynamicUser through NSS (no nss-systemd), and the AWS CLI looks up a home directory.
grep -qx 'Environment=HOME=/nonexistent' "$host/otelcol-secrets.service"

# systemd resolves the templates from an instance name and checks that every ExecStart exists.
docker run --rm --platform linux/arm64 -v "$PWD/$host:/host:ro" "$al2023" bash -euo pipefail -c '
  dnf install -y -q --setopt=install_weak_deps=False systemd >/dev/null
  install -m 0644 /host/caddy.service /host/sereno-api@.service /host/sereno-worker@.service \
    /host/sereno-expiry.service /host/sereno-expiry.timer /host/otelcol.service /host/otelcol-secrets.service \
    /etc/systemd/system/
  for bin in /usr/bin/caddy /opt/sereno/api/8081/api /opt/sereno/worker/a/worker /usr/local/bin/sereno-expiry \
    /usr/bin/otelcol-contrib /usr/local/bin/otelcol-secrets; do
    install -D -m 0755 /dev/null "$bin"
  done
  install -d /etc/otelcol && : >/etc/otelcol/env
  out="$(systemd-analyze verify caddy.service sereno-api@8081.service sereno-worker@a.service \
    sereno-expiry.service sereno-expiry.timer otelcol.service otelcol-secrets.service 2>&1)" || { echo "$out" >&2; exit 1; }
  # verify exits 0 on warnings; any message about these units is a defect.
  if grep -E "(caddy|sereno-api@|sereno-worker@|sereno-expiry|otelcol)" <<<"$out" >&2; then exit 1; fi
  # The service sandbox, scored offline (0-100, lower is tighter): a dropped hardening directive fails.
  # The Collector units are held at their score (1.8), so dropping a scored directive fails.
  for check in sereno-api@8081.service:48 sereno-worker@a.service:48 otelcol.service:18 otelcol-secrets.service:18; do
    unit="${check%:*}" threshold="${check#*:}"
    systemd-analyze security --offline=true --threshold="$threshold" "$unit" >/dev/null 2>&1 \
      || { systemd-analyze security --offline=true "$unit" | tail -1 >&2; exit 1; }
  done
'

echo "host files valid (caddy $caddy_version, systemd on AL2023)"

#!/usr/bin/env bash
# Copies Caddy's data (certificates and ACME account) to s3://<artifacts>/caddy/, from where cloud-init
# restores it on the next staging host, so each session reuses the certificates instead of asking Let's
# Encrypt for new ones (rate limits: https://letsencrypt.org/docs/rate-limits/). Staging only.
# Usage: sereno-tls-backup
set -euo pipefail

[ $# -eq 0 ] || { echo "usage: $(basename "$0")" >&2; exit 2; }

if [ -z "${ARTIFACTS_BUCKET:-}" ]; then
  # shellcheck source=/dev/null
  . /etc/sereno/deploy.env
fi
# Caddy's data directory for a service whose HOME is /var/lib/caddy:
# https://caddyserver.com/docs/conventions#data-directory
data="${CADDY_DATA:-/var/lib/caddy/.local/share/caddy}"

if [ ! -d "$data/certificates" ]; then
  echo "no certificates in $data yet; nothing to back up"
  exit 0
fi

# Locks are held by the running Caddy and mean nothing to the next host. Nothing is deleted in the
# bucket, so a host that lost its certificates cannot erase the copies.
aws s3 sync "$data/" "s3://$ARTIFACTS_BUCKET/caddy/" --exclude 'locks/*' --only-show-errors

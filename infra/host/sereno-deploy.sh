#!/usr/bin/env bash
# Installs a release from the artifacts bucket and restarts its service.
# Usage: sereno-deploy <service> <version> <sha256>
# Exits 2 on bad arguments, 3 when the download does not match the SHA-256 and 4 when the version
# is already installed with other bytes; in all three cases nothing on the host changes.
# Redeploying installed bytes (a rollback) only moves current and restarts.
set -euo pipefail

usage() { echo "usage: $(basename "$0") <api|worker> <version> <sha256>" >&2; exit 2; }

[ $# -eq 3 ] || usage
service="$1" version="$2" sha256="$3"
case "$service" in
  api) unit="sereno-api@8081.service" ;;
  worker) unit="sereno-worker@a.service" ;;
  *) usage ;;
esac
[[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
case "$version" in current | current.new) usage ;; esac
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || usage

if [ -z "${ARTIFACTS_BUCKET:-}" ]; then
  # shellcheck source=/dev/null
  . /etc/sereno/deploy.env
fi
root="${SERENO_ROOT:-/opt/sereno}/$service"

download="$(mktemp -d)"
trap 'rm -rf "$download"' EXIT
aws s3 cp "s3://$ARTIFACTS_BUCKET/releases/$service/$version/$service" "$download/$service" --only-show-errors

actual="$(sha256sum "$download/$service" | cut -d' ' -f1)"
if [ "$actual" != "$sha256" ]; then
  echo "checksum mismatch for $service $version: got $actual, want $sha256" >&2
  exit 3
fi

installed="$root/$version/$service"
if [ -e "$installed" ]; then
  if ! cmp -s "$download/$service" "$installed"; then
    echo "$service $version is already installed with other bytes; publish a new version" >&2
    exit 4
  fi
else
  mkdir -p "$root/$version"
  install -m 0755 "$download/$service" "$installed"
fi

# rename(2) replaces the link in one step, so the unit never sees a missing current.
ln -sfn "$version" "$root/current.new"
python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$root/current.new" "$root/current"

systemctl restart "$unit"
echo "$service $version is current"

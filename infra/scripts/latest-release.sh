#!/usr/bin/env bash
# Prints "<version> <sha256>" of a service's latest release in the artifacts bucket: the newest
# releases/<service>/<commit>/<service> (release.yml uploads the binary last), with the SHA-256 of its
# <service>.sha256. Only commit versions count, so a drill build (drill-<commit>) never deploys as the
# latest release.
# Exits 1 when there is no release and 2 on bad arguments.
# Usage: latest-release.sh <bucket> <service>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <bucket> <service>" >&2; exit 2; }

[ $# -eq 2 ] && [[ "$2" =~ ^[a-z0-9-]+$ ]] || usage
bucket="$1" service="$2"

version="$(aws s3api list-objects-v2 --bucket "$bucket" --prefix "releases/$service/" --output json |
  jq -r --arg service "$service" '
    [.Contents // [] | .[] | select(.Key | test("^releases/\($service)/[0-9a-f]{40}/\($service)$"))]
    | max_by(.LastModified) // empty | .Key | split("/")[2]')"
[ -n "$version" ] || { echo "no $service release in s3://$bucket/releases/$service/" >&2; exit 1; }

sha256="$(aws s3 cp "s3://$bucket/releases/$service/$version/$service.sha256" - | cut -d' ' -f1)"
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || { echo "releases/$service/$version/$service.sha256 holds no SHA-256" >&2; exit 1; }

echo "$version $sha256"

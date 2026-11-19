#!/usr/bin/env bash
# Builds a workspace binary for the host, in the AL2023 arm64 image of
# infra/build/al2023.Dockerfile so that its glibc matches the server's:
# dist/<package> and dist/<package>.sha256. The same commit gives the same bytes.
# FEATURES, comma-separated, builds the package with those Cargo features (drills only).
# Further options go to docker buildx build, such as --no-cache or --cache-from/--cache-to.
# Usage: build-release.sh <package> [<buildx option>...]
set -euo pipefail

usage() { echo "usage: $(basename "$0") <package> [<buildx option>...]" >&2; exit 2; }

[ $# -ge 1 ] && [[ "$1" =~ ^[a-z0-9-]+$ ]] || usage
package="$1"
shift
features="${FEATURES:-}"
[[ "$features" =~ ^([a-z0-9_-]+(,[a-z0-9_-]+)*)?$ ]] || usage
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/dist"

docker buildx build \
  --platform linux/arm64 \
  --file "$root/infra/build/al2023.Dockerfile" \
  --build-arg "PACKAGE=$package" \
  --build-arg "FEATURES=$features" \
  --target release \
  --output "type=local,dest=$out" \
  "$@" \
  "$root"

if command -v sha256sum >/dev/null; then sha256=(sha256sum); else sha256=(shasum -a 256); fi
(cd "$out" && "${sha256[@]}" "$package" | tee "$package.sha256")

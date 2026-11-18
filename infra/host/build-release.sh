#!/usr/bin/env bash
# Builds a workspace binary for the host, in the AL2023 arm64 image of
# infra/build/al2023.Dockerfile so that its glibc matches the server's:
# dist/<package> and dist/<package>.sha256. The same commit gives the same bytes.
# Usage: build-release.sh <package>
set -euo pipefail

if [ $# -ne 1 ] || ! [[ "$1" =~ ^[a-z0-9-]+$ ]]; then
  echo "usage: $(basename "$0") <package>" >&2
  exit 2
fi
package="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/dist"

docker buildx build \
  --platform linux/arm64 \
  --file "$root/infra/build/al2023.Dockerfile" \
  --build-arg "PACKAGE=$package" \
  --target release \
  --output "type=local,dest=$out" \
  "$root"

if command -v sha256sum >/dev/null; then sha256=(sha256sum); else sha256=(shasum -a 256); fi
(cd "$out" && "${sha256[@]}" "$package" | tee "$package.sha256")

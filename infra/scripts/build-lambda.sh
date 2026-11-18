#!/usr/bin/env bash
# Builds a workspace binary as a Lambda zip for provided.al2023 on arm64:
# target/lambda/<package>/bootstrap.zip. The same commit gives the same SHA-256, so the
# function's source_code_hash only changes when the code does.
# Usage: build-lambda.sh <package>
set -euo pipefail

[ $# -eq 1 ] && [[ "$1" =~ ^[a-z0-9-]+$ ]] || { echo "usage: $(basename "$0") <package>" >&2; exit 2; }
package="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/target/lambda/$package"

docker buildx build \
  --platform linux/arm64 \
  --file "$root/infra/build/al2023.Dockerfile" \
  --build-arg "PACKAGE=$package" \
  --target lambda \
  --output "type=local,dest=$out" \
  "$root"

shasum -a 256 "$out/bootstrap.zip"

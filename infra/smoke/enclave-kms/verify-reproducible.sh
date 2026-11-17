#!/usr/bin/env bash
# Proves the enclave image is reproducible: two clean builds of the genuine image give the same PCR0
# and the tampered image (one extra file) gives another. All three share one throwaway signing key,
# so only PCR0 can tell them apart. Runs on the Nitro Enclaves parent instance.
# Usage: verify-reproducible.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

SIGNING_DIR="$(mktemp -d)"
export SIGNING_DIR
trap 'rm -rf "$SIGNING_DIR"' EXIT

pcr0() { jq -er .Measurements.PCR0 "$here/out/$1.pcrs.json"; }

bash "$here/build-eif.sh" genuine --clean
first="$(pcr0 genuine)"
bash "$here/build-eif.sh" genuine --clean
second="$(pcr0 genuine)"
bash "$here/build-eif.sh" tampered
tampered="$(pcr0 tampered)"

if [ "$first" != "$second" ]; then
  echo "PCR0 changed across clean rebuilds: $first then $second" >&2
  exit 1
fi
echo "PCR0 stable across rebuilds: $second"

if [ "$tampered" = "$second" ]; then
  echo "tampered PCR0 equals the genuine one: $tampered" >&2
  exit 1
fi
echo "tampered PCR0 differs: $tampered"

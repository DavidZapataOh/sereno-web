#!/usr/bin/env bash
# Builds the enclave image file of one variant and records its measurements.
# Usage: build-eif.sh <genuine|tampered> [--clean]
#   --clean  rebuild every layer (docker build --no-cache)
# Writes out/<variant>.eif, out/<variant>.pcrs.json (PCR0, PCR1, PCR2, PCR8), out/signing-cert.pem
# and out/host, the parent-side binary from the same build.
# Signs with the ECDSA P-384 key in $SIGNING_DIR, creating it there if missing; without SIGNING_DIR
# the key is created for this build only. Either way the caller's exit deletes it.
# https://docs.aws.amazon.com/enclaves/latest/user/cmd-nitro-build-enclave.html
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="$here/out"

case "${1:-}" in
  genuine | tampered) variant="$1" ;;
  *)
    echo "usage: $(basename "$0") <genuine|tampered> [--clean]" >&2
    exit 2
    ;;
esac
cache=()
case "${2:-}" in
  "") ;;
  --clean) cache=(--no-cache) ;;
  *)
    echo "usage: $(basename "$0") <genuine|tampered> [--clean]" >&2
    exit 2
    ;;
esac

if [ -z "${SIGNING_DIR:-}" ]; then
  SIGNING_DIR="$(mktemp -d)"
  trap 'rm -rf "$SIGNING_DIR"' EXIT
fi
key="$SIGNING_DIR/key.pem"
cert="$SIGNING_DIR/cert.pem"
if [ ! -f "$key" ]; then
  # A run-enclave with an expired signing certificate fails, so one day covers the checks that follow.
  (umask 077 && openssl ecparam -name secp384r1 -genkey -noout -out "$key")
  openssl req -new -x509 -sha384 -days 1 -key "$key" -subj "/CN=smoke-enclave" -out "$cert"
fi

mkdir -p "$out"
dockerfile="$here/Dockerfile"
context="$here/.."
docker build "${cache[@]}" --target "$variant" --tag "smoke-enclave:$variant" --file "$dockerfile" "$context"
docker build --target builder --tag smoke-enclave-builder --file "$dockerfile" "$context"
docker run --rm smoke-enclave-builder cat target/aarch64-unknown-linux-musl/release/host >"$out/host"
chmod +x "$out/host"
cp "$cert" "$out/signing-cert.pem"

measurements="$(nitro-cli build-enclave --docker-uri "smoke-enclave:$variant" --output-file "$out/$variant.eif" \
  --signing-certificate "$cert" --private-key "$key")"
# nitro-cli prints a status line before the JSON document.
sed -n '/^{/,$p' <<<"$measurements" | jq -e '.Measurements | has("PCR0") and has("PCR8")' >/dev/null
sed -n '/^{/,$p' <<<"$measurements" >"$out/$variant.pcrs.json"
jq . "$out/$variant.pcrs.json"

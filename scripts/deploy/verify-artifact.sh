#!/usr/bin/env bash
# Verifies a release against its Sigstore bundle and the release signing key's public key: the bundle's
# ECDSA P-256 SHA-256 signature (cosign sign-blob with the environment's AWS KMS key) must verify over
# the file's bytes. Needs only python3 and openssl, so the hosts run it as they are.
# The public key is in SSM at /sereno/<env>/release-signing/public-key.
# Exits 0 when the signature verifies, 1 when it does not and 2 on bad arguments or a missing file.
# Usage: verify-artifact.sh <file> <bundle> <public-key.pem>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <file> <bundle> <public-key.pem>" >&2; exit 2; }

[ $# -eq 3 ] || usage
file="$1" bundle="$2" key="$3"
for path in "$file" "$bundle" "$key"; do
  [ -f "$path" ] || { echo "no such file: $path" >&2; exit 2; }
done

signature="$(mktemp)"
trap 'rm -f "$signature"' EXIT

# https://github.com/sigstore/protobuf-specs (Bundle v0.3: messageSignature.signature, base64 DER).
if ! python3 - "$bundle" >"$signature" 2>/dev/null <<'PY'; then
import base64, json, sys

with open(sys.argv[1], "rb") as f:
    bundle = json.load(f)
if not bundle.get("mediaType", "").startswith("application/vnd.dev.sigstore.bundle"):
    sys.exit(1)
sys.stdout.buffer.write(base64.b64decode(bundle["messageSignature"]["signature"], validate=True))
PY
  echo "$bundle is not a Sigstore bundle with a message signature" >&2
  exit 1
fi

if ! openssl dgst -sha256 -verify "$key" -signature "$signature" "$file" >/dev/null 2>&1; then
  echo "$file is not signed by the key in $key" >&2
  exit 1
fi

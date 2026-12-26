#!/usr/bin/env bash
# Verifies a release before it is installed as <service> <version>. The directory holds the release as
# published under releases/<service>/<version>/: the binary <service>, its statement <service>.release
# ("<service> <version> <sha256>", one line) and the statement's Sigstore bundle <service>.sigstore.json,
# signed by the environment's AWS KMS release key (cosign sign-blob, ECDSA P-256 SHA-256).
# The release passes when the signature verifies against the public key, the statement names this
# service and version, and its SHA-256 is the binary's. So a release copied under another service or
# version, or a drill build under its commit, is refused.
# The public key, from SSM /sereno/<env>/release-signing/public-key, is the trust root: whoever can write
# that parameter decides what the hosts accept. The statement is read once, into a private copy that both
# checks use, and its bytes are never printed. Needs only python3, openssl and cmp, as on the hosts.
# Exits 0 when the release verifies, 1 when it does not and 2 on bad arguments or a missing file.
# Usage: verify-artifact.sh <service> <version> <dir> <public-key.pem>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <service> <version> <dir> <public-key.pem>" >&2; exit 2; }

[ $# -eq 4 ] || usage
service="$1" version="$2" dir="$3" key="$4"
[[ "$service" =~ ^[a-z0-9-]+$ ]] || usage
[[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
binary="$dir/$service" statement="$dir/$service.release" bundle="$dir/$service.sigstore.json"
for path in "$binary" "$statement" "$bundle" "$key"; do
  [ -f "$path" ] || { echo "no such file: $path" >&2; exit 2; }
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
signature="$work/signature"
# A statement is one short line; more bytes than this can only fail the comparison below.
head -c 1024 "$statement" >"$work/statement"
statement="$work/statement"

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

if ! openssl dgst -sha256 -verify "$key" -signature "$signature" "$statement" >/dev/null 2>&1; then
  echo "the statement of $service $version is not signed by the key in $key" >&2
  exit 1
fi

# hashlib.file_digest needs Python 3.11; AL2023 ships 3.9.
sha256="$(python3 - "$binary" <<'PY'
import hashlib, sys

digest = hashlib.sha256()
with open(sys.argv[1], "rb") as f:
    for chunk in iter(lambda: f.read(1 << 20), b""):
        digest.update(chunk)
print(digest.hexdigest())
PY
)"
if ! printf '%s %s %s\n' "$service" "$version" "$sha256" | cmp -s - "$statement"; then
  echo "the signed statement is not $service $version with SHA-256 $sha256" >&2
  exit 1
fi

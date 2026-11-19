#!/usr/bin/env bash
# Verifies a release against its Sigstore bundle (cosign sign-blob, keyless): the bytes are the ones
# signed, and the signing certificate was issued to the release workflow on main by GitHub's OIDC.
# CERTIFICATE_IDENTITY_REGEXP and CERTIFICATE_OIDC_ISSUER override the trusted signer.
# Exits 0 when the signature verifies, 1 when it does not and 2 on bad arguments or a missing file.
# Usage: verify-artifact.sh <file> <bundle>
set -euo pipefail

usage() { echo "usage: $(basename "$0") <file> <bundle>" >&2; exit 2; }

[ $# -eq 2 ] || usage
file="$1" bundle="$2"
[ -f "$file" ] || { echo "no such file: $file" >&2; exit 2; }
[ -f "$bundle" ] || { echo "no such bundle: $bundle" >&2; exit 2; }

# The certificate names the workflow that ran (job_workflow_ref): release.yml, also when a deploy
# workflow calls it.
identity="${CERTIFICATE_IDENTITY_REGEXP:-^https://github\.com/DavidZapataOh/sereno-web/\.github/workflows/release\.yml@refs/heads/main$}"
issuer="${CERTIFICATE_OIDC_ISSUER:-https://token.actions.githubusercontent.com}"

if ! cosign verify-blob --bundle "$bundle" \
  --certificate-identity-regexp "$identity" \
  --certificate-oidc-issuer "$issuer" \
  "$file"; then
  echo "$file is not signed by $identity" >&2
  exit 1
fi

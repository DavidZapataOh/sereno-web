#!/usr/bin/env bats
# Runs verify-artifact.sh against bundles that cosign writes with the release signing config and a local
# P-256 key: the same ECDSA P-256 SHA-256 signature AWS KMS returns for the release key. Offline.

setup_file() {
  export KEYS="$BATS_FILE_TMPDIR"
  local config="$BATS_TEST_DIRNAME/../signing-config.json"
  for name in release foreign; do
    openssl ecparam -name prime256v1 -genkey -noout -out "$KEYS/$name.ec.pem"
    openssl pkcs8 -topk8 -nocrypt -in "$KEYS/$name.ec.pem" -out "$KEYS/$name.key.pem"
    openssl ec -in "$KEYS/$name.ec.pem" -pubout -out "$KEYS/$name.pub" 2>/dev/null
    COSIGN_PASSWORD=test cosign import-key-pair --key "$KEYS/$name.key.pem" --output-key-prefix "$KEYS/$name" >/dev/null
  done
  head -c 4096 /dev/urandom >"$KEYS/api"
  for name in release foreign; do
    COSIGN_PASSWORD=test cosign sign-blob --key "$KEYS/$name.key" --signing-config "$config" \
      --bundle "$KEYS/api.$name.sigstore.json" "$KEYS/api" >/dev/null 2>&1
  done
}

setup() {
  script="$BATS_TEST_DIRNAME/../verify-artifact.sh"
}

@test "accepts a release signed by the release key" {
  run "$script" "$KEYS/api" "$KEYS/api.release.sigstore.json" "$KEYS/release.pub"

  [ "$status" -eq 0 ]
}

@test "agrees with cosign, which accepts the same bundle offline" {
  run cosign verify-blob --key "$KEYS/release.pub" --bundle "$KEYS/api.release.sigstore.json" \
    --insecure-ignore-tlog=true "$KEYS/api"

  [ "$status" -eq 0 ]
}

@test "rejects a release signed by another key" {
  run "$script" "$KEYS/api" "$KEYS/api.foreign.sigstore.json" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects bytes that are not the ones signed" {
  { cat "$KEYS/api"; echo; } >"$BATS_TEST_TMPDIR/api"

  run "$script" "$BATS_TEST_TMPDIR/api" "$KEYS/api.release.sigstore.json" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a bundle without a signature" {
  jq 'del(.messageSignature.signature)' "$KEYS/api.release.sigstore.json" >"$BATS_TEST_TMPDIR/bundle.json"

  run "$script" "$KEYS/api" "$BATS_TEST_TMPDIR/bundle.json" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a file that is not a bundle" {
  run "$script" "$KEYS/api" "$KEYS/api" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a missing bundle" {
  run "$script" "$KEYS/api" /nonexistent "$KEYS/release.pub"

  [ "$status" -eq 2 ]
}

@test "rejects a missing file" {
  run "$script" /nonexistent "$KEYS/api.release.sigstore.json" "$KEYS/release.pub"

  [ "$status" -eq 2 ]
}

@test "rejects a missing public key" {
  run "$script" "$KEYS/api" "$KEYS/api.release.sigstore.json" /nonexistent

  [ "$status" -eq 2 ]
}

@test "rejects a call without a file, a bundle and a public key" {
  run "$script" "$KEYS/api" "$KEYS/api.release.sigstore.json"

  [ "$status" -eq 2 ]
}

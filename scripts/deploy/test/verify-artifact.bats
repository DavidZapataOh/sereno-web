#!/usr/bin/env bats
# Runs verify-artifact.sh with the real cosign against a real public Sigstore bundle: syft 1.56.0's
# checksums.txt, signed keyless by https://github.com/anchore/syft/.github/workflows/release.yaml on
# main. cosign fetches Sigstore's trusted root, so these tests need the network.

setup() {
  script="$BATS_TEST_DIRNAME/../verify-artifact.sh"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
}

@test "accepts a blob signed by the identity it is told to trust" {
  CERTIFICATE_IDENTITY_REGEXP='^https://github\.com/anchore/syft/\.github/workflows/release\.yaml@refs/heads/main$' \
    run "$script" "$fixtures/foreign.bin" "$fixtures/foreign.sigstore.json"

  [ "$status" -eq 0 ]
}

@test "rejects a blob signed by another identity" {
  run "$script" "$fixtures/foreign.bin" "$fixtures/foreign.sigstore.json"

  [ "$status" -eq 1 ]
}

@test "rejects a blob signed by the right identity but from another issuer" {
  CERTIFICATE_IDENTITY_REGEXP='^https://github\.com/anchore/syft/\.github/workflows/release\.yaml@refs/heads/main$' \
    CERTIFICATE_OIDC_ISSUER=https://accounts.google.com \
    run "$script" "$fixtures/foreign.bin" "$fixtures/foreign.sigstore.json"

  [ "$status" -eq 1 ]
}

@test "rejects bytes that are not the ones signed" {
  { cat "$fixtures/foreign.bin"; echo; } >"$BATS_TEST_TMPDIR/tampered.bin"

  CERTIFICATE_IDENTITY_REGEXP='^https://github\.com/anchore/syft/\.github/workflows/release\.yaml@refs/heads/main$' \
    run "$script" "$BATS_TEST_TMPDIR/tampered.bin" "$fixtures/foreign.sigstore.json"

  [ "$status" -eq 1 ]
}

@test "rejects a missing bundle" {
  run "$script" "$fixtures/foreign.bin" /nonexistent

  [ "$status" -eq 2 ]
}

@test "rejects a missing file" {
  run "$script" /nonexistent "$fixtures/foreign.sigstore.json"

  [ "$status" -eq 2 ]
}

@test "rejects a call without exactly a file and a bundle" {
  run "$script" "$fixtures/foreign.bin"

  [ "$status" -eq 2 ]
}

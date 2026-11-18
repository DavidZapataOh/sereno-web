#!/usr/bin/env bats
# Runs sereno-tls-backup.sh against a fake aws placed first on PATH.

setup() {
  script="$BATS_TEST_DIRNAME/../sereno-tls-backup.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export CADDY_DATA="$BATS_TEST_TMPDIR/caddy"
  export ARTIFACTS_BUCKET="sereno-artifacts-111111111111"
  export CALLS="$BATS_TEST_TMPDIR/calls"

  mkdir -p "$fakes" "$CADDY_DATA/certificates/acme-v02.api.letsencrypt.org-directory/api.staging.sereno.finance"
  : >"$CALLS"
  cat >"$fakes/aws" <<'FAKE'
#!/bin/sh
echo "aws $*" >>"$CALLS"
exit "${FAKE_AWS_STATUS:-0}"
FAKE
  chmod +x "$fakes/aws"
  PATH="$fakes:$PATH"
}

@test "copies Caddy's data to caddy/ in the artifacts bucket, where cloud-init restores it from" {
  run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(cat "$CALLS")" = "aws s3 sync $CADDY_DATA/ s3://sereno-artifacts-111111111111/caddy/ --exclude locks/* --only-show-errors" ]
}

@test "a host without certificates yet has nothing to copy" {
  rm -r "$CADDY_DATA/certificates"

  run bash "$script"

  [ "$status" -eq 0 ]
  [ ! -s "$CALLS" ]
  [[ "$output" == *"no certificates"* ]]
}

@test "a failed upload fails the backup" {
  FAKE_AWS_STATUS=1 run bash "$script"

  [ "$status" -ne 0 ]
}

@test "takes no arguments" {
  run bash "$script" s3://elsewhere/

  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

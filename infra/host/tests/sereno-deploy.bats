#!/usr/bin/env bats
# Runs sereno-deploy.sh against fake aws and systemctl commands placed first on PATH.

setup() {
  script="$BATS_TEST_DIRNAME/../sereno-deploy.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export SERENO_ROOT="$BATS_TEST_TMPDIR/opt"
  export ARTIFACTS_BUCKET="sereno-artifacts-111111111111"
  export CALLS="$BATS_TEST_TMPDIR/calls"
  export RELEASE="$BATS_TEST_TMPDIR/release"

  mkdir -p "$fakes" "$SERENO_ROOT/api/v1"
  printf '#!/bin/sh\necho v1\n' >"$SERENO_ROOT/api/v1/api"
  ln -s v1 "$SERENO_ROOT/api/current"
  printf '#!/bin/sh\necho v2\n' >"$RELEASE"
  : >"$CALLS"

  # aws s3 cp <source> <destination>: serves the release file for the expected key only.
  cat >"$fakes/aws" <<'EOF'
#!/bin/sh
echo "aws $*" >>"$CALLS"
[ "$1 $2 $3" = "s3 cp s3://$ARTIFACTS_BUCKET/releases/api/v2/api" ] || exit 1
cp "$RELEASE" "$4"
EOF
  cat >"$fakes/systemctl" <<'EOF'
#!/bin/sh
echo "systemctl $*" >>"$CALLS"
EOF
  chmod +x "$fakes/aws" "$fakes/systemctl"
  PATH="$fakes:$PATH"
}

release_sha256() {
  sha256sum "$RELEASE" | cut -d' ' -f1
}

@test "a wrong checksum exits 3 and leaves current untouched" {
  run bash "$script" api v2 "$(printf '0%.0s' {1..64})"

  [ "$status" -eq 3 ]
  [ "$(readlink "$SERENO_ROOT/api/current")" = v1 ]
  [ ! -e "$SERENO_ROOT/api/v2" ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "a matching checksum installs the version, moves current and restarts the API" {
  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/current")" = v2 ]
  [ -x "$SERENO_ROOT/api/v2/api" ]
  cmp "$RELEASE" "$SERENO_ROOT/api/current/api"
  grep -qx 'systemctl restart sereno-api@8081.service' "$CALLS"
}

@test "an unsafe version is rejected before anything is downloaded" {
  run bash "$script" api ../v2 "$(release_sha256)"

  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
  [ "$(readlink "$SERENO_ROOT/api/current")" = v1 ]
}

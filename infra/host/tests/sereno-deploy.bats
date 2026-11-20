#!/usr/bin/env bats
# Runs sereno-deploy.sh against fake aws, systemctl, flock and sereno-canary commands placed first on PATH,
# with the real verify-artifact.sh. Releases are signed as the release key signs them (ECDSA P-256 SHA-256
# over the statement, in a Sigstore bundle), with a key made for the test.

setup_file() {
  export KEYS="$BATS_FILE_TMPDIR"
  for name in release foreign; do
    openssl ecparam -name prime256v1 -genkey -noout -out "$KEYS/$name.key" 2>/dev/null
    openssl ec -in "$KEYS/$name.key" -pubout -out "$KEYS/$name.pub" 2>/dev/null
  done
}

setup() {
  script="$BATS_TEST_DIRNAME/../sereno-deploy.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export SERENO_ROOT="$BATS_TEST_TMPDIR/opt"
  export ARTIFACTS_BUCKET="sereno-artifacts-111111111111" SERENO_ENV=staging
  export CADDY_WEIGHTS="$BATS_TEST_TMPDIR/weights.env" SERENO_DEPLOY_LOCK="$BATS_TEST_TMPDIR/deploy.lock"
  export CANARY_STATE="$BATS_TEST_TMPDIR/canary.state"
  export CALLS="$BATS_TEST_TMPDIR/calls" RELEASES="$BATS_TEST_TMPDIR/releases"

  mkdir -p "$fakes" "$SERENO_ROOT/api/v1"
  printf '#!/bin/sh\necho v1\n' >"$SERENO_ROOT/api/v1/api"
  ln -s v1 "$SERENO_ROOT/api/8081"
  printf 'W8081=100\nW8082=0\n' >"$CADDY_WEIGHTS"
  release api v2 'echo v2'
  : >"$CALLS"

  # aws s3 cp <source> <destination> serves the published files; ssm get-parameter the public key.
  cat >"$fakes/aws" <<'EOF'
#!/bin/sh
echo "aws $*" >>"$CALLS"
case "$1 $2" in
  "s3 cp")
    key="${3#s3://$ARTIFACTS_BUCKET/releases/}"
    [ "$key" != "$3" ] && [ -f "$RELEASES/$key" ] || exit 1
    cp "$RELEASES/$key" "$4" ;;
  "ssm get-parameter")
    [ "$*" = "ssm get-parameter --name /sereno/$SERENO_ENV/release-signing/public-key --query Parameter.Value --output text" ] || exit 1
    cat "$KEYS/release.pub" ;;
  *) exit 1 ;;
esac
EOF
  cat >"$fakes/systemctl" <<'EOF'
#!/bin/sh
echo "systemctl $*" >>"$CALLS"
EOF
  cat >"$fakes/flock" <<'EOF'
#!/bin/sh
echo "flock $*" >>"$CALLS"
[ -z "${LOCKED:-}" ]
EOF
  cat >"$fakes/sereno-canary" <<'EOF'
#!/bin/sh
echo "sereno-canary $*" >>"$CALLS"
exit "${CANARY_EXIT:-0}"
EOF
  # Runs the command as the transient unit would, with the exit status it gives (MIGRATE_EXIT).
  cat >"$fakes/systemd-run" <<'EOF'
#!/bin/sh
echo "systemd-run $*" >>"$CALLS"
if { true >&9; } 2>/dev/null; then echo "systemd-run holds the deploy lock" >>"$CALLS"; fi
exit "${MIGRATE_EXIT:-0}"
EOF
  ln -s "$BATS_TEST_DIRNAME/../../../scripts/deploy/verify-artifact.sh" "$fakes/sereno-verify-artifact"
  chmod +x "$fakes/aws" "$fakes/systemctl" "$fakes/flock" "$fakes/sereno-canary" "$fakes/systemd-run"
  PATH="$fakes:$PATH"
}

# release <service> <version> <command> [key]: publishes a release whose binary runs <command>, signed
# with <key> (the release key by default).
release() {
  local service="$1" version="$2" dir="$RELEASES/$1/$2"
  mkdir -p "$dir"
  printf '#!/bin/sh\n%s\n' "$3" >"$dir/$service"
  printf '%s %s %s\n' "$service" "$version" "$(sha256 "$dir/$service")" >"$dir/$service.release"
  sign "$dir/$service.release" "${4:-release}" >"$dir/$service.sigstore.json"
}

sign() {
  openssl dgst -sha256 -sign "$KEYS/$2.key" "$1" | base64 | tr -d '\n' |
    jq -Rc '{mediaType: "application/vnd.dev.sigstore.bundle.v0.3+json", messageSignature: {messageDigest: {algorithm: "SHA2_256"}, signature: .}}'
}

sha256() {
  shasum -a 256 "$1" | cut -d' ' -f1
}

release_sha256() {
  sha256 "$RELEASES/${1:-api}/${2:-v2}/${1:-api}"
}

untouched() {
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  [ ! -e "$SERENO_ROOT/api/v2" ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "a wrong checksum exits 3 and leaves the host untouched" {
  run bash "$script" api v2 "$(printf '0%.0s' {1..64})"

  [ "$status" -eq 3 ]
  untouched
}

@test "a release signed by another key exits 3 and leaves the host untouched" {
  release api v2 'echo v2' foreign

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 3 ]
  untouched
}

@test "a release published under another version exits 3, even with the right checksum" {
  release api v3 'echo v2'
  mv "$RELEASES/api/v3/api.release" "$RELEASES/api/v2/api.release"
  mv "$RELEASES/api/v3/api.sigstore.json" "$RELEASES/api/v2/api.sigstore.json"

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 3 ]
  untouched
}

@test "the release is checked against the environment's public key, in a private directory removed after" {
  run bash "$script" install api v2 "$(release_sha256)"

  [ "$status" -eq 0 ]
  grep -qx "aws ssm get-parameter --name /sereno/staging/release-signing/public-key --query Parameter.Value --output text" "$CALLS"
  for file in api api.release api.sigstore.json; do
    dir="$(grep "^aws s3 cp s3://$ARTIFACTS_BUCKET/releases/api/v2/$file " "$CALLS" | awk '{print $5}' | xargs dirname)"
    [ -n "$dir" ] && [ ! -e "$dir" ]
  done
}

@test "a matching release is installed, linked to the serving port and restarted there" {
  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v2 ]
  [ -x "$SERENO_ROOT/api/v2/api" ]
  cmp "$RELEASES/api/v2/api" "$SERENO_ROOT/api/8081/api"
  grep -qx 'systemctl restart sereno-api@8081.service' "$CALLS"
  [ ! -e "$SERENO_ROOT/api/8082" ]
}

@test "after a canary moved traffic to 8082, a direct deploy replaces 8082" {
  rm "$SERENO_ROOT/api/8081" && ln -s v1 "$SERENO_ROOT/api/8082"
  printf 'W8081=0\nW8082=100\n' >"$CADDY_WEIGHTS"

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/8082")" = v2 ]
  grep -qx 'systemctl restart sereno-api@8082.service' "$CALLS"
  [ "$(grep -c 'sereno-api@8081' "$CALLS")" -eq 0 ]
}

@test "a direct deploy refuses while traffic is split" {
  printf 'W8081=90\nW8082=10\n' >"$CADDY_WEIGHTS"

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 1 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "a worker release is installed on the slot given, with its Build ID, and started there" {
  release worker v2 'echo worker'
  mkdir -p "$SERENO_ROOT/worker/v1" && ln -s v1 "$SERENO_ROOT/worker/a"

  run bash "$script" worker b v2 "$(release_sha256 worker)"

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/worker/b")" = v2 ]
  [ "$(cat "$SERENO_ROOT/worker/b/build.env")" = TEMPORAL_BUILD_ID=v2 ]
  [ "$(stat -f %Lp "$SERENO_ROOT/worker/v2/build.env" 2>/dev/null || stat -c %a "$SERENO_ROOT/worker/v2/build.env")" = 644 ]
  grep -qx 'systemctl enable sereno-worker@b.service' "$CALLS"
  grep -qx 'systemctl restart sereno-worker@b.service' "$CALLS"
  # The other slot keeps its version and its worker.
  [ "$(readlink "$SERENO_ROOT/worker/a")" = v1 ]
  [ "$(grep -c 'sereno-worker@a' "$CALLS")" -eq 0 ]
}

@test "install of a worker writes its Build ID beside it, and only that" {
  release worker v2 'echo worker'

  run bash "$script" install worker v2 "$(release_sha256 worker)"

  [ "$status" -eq 0 ]
  [ "$(cat "$SERENO_ROOT/worker/v2/build.env")" = TEMPORAL_BUILD_ID=v2 ]
  [ ! -e "$SERENO_ROOT/worker/a" ] && [ ! -e "$SERENO_ROOT/worker/b" ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "a worker goes to a named slot only: no direct deploy, no other slot, no API slot" {
  release worker v2 'echo worker'
  for args in "worker v2 $(release_sha256 worker)" "worker c v2 $(release_sha256 worker)" "api a v2 $(release_sha256)" \
    "canary worker v2 $(release_sha256 worker)"; do
    # shellcheck disable=SC2086
    run bash "$script" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done

  [ ! -s "$CALLS" ]
}

@test "a worker release that does not verify leaves the slot untouched" {
  release worker v2 'echo worker' foreign
  mkdir -p "$SERENO_ROOT/worker/v1" && ln -s v1 "$SERENO_ROOT/worker/b"

  run bash "$script" worker b v2 "$(release_sha256 worker)"

  [ "$status" -eq 3 ]
  [ "$(readlink "$SERENO_ROOT/worker/b")" = v1 ]
  [ ! -e "$SERENO_ROOT/worker/v2" ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "install only installs: no link moves and no unit changes" {
  run bash "$script" install api v2 "$(release_sha256)"

  [ "$status" -eq 0 ]
  [ -x "$SERENO_ROOT/api/v2/api" ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "install of the restore validator points current at it, atomically, and touches no unit" {
  release restore-validator v2 'echo validator'
  mkdir -p "$SERENO_ROOT/restore-validator/v1" && ln -s v1 "$SERENO_ROOT/restore-validator/current"

  run bash "$script" install restore-validator v2 "$(release_sha256 restore-validator)"

  [ "$status" -eq 0 ]
  [ -x "$SERENO_ROOT/restore-validator/v2/restore-validator" ]
  [ "$(readlink "$SERENO_ROOT/restore-validator/current")" = v2 ]
  [ ! -e "$SERENO_ROOT/restore-validator/current.new" ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "the restore validator is only installed: no deploy, canary, slot or version named current" {
  release restore-validator v2 'echo validator'
  release restore-validator current 'echo validator'
  for args in "restore-validator v2 $(release_sha256 restore-validator)" \
    "canary restore-validator v2 $(release_sha256 restore-validator)" \
    "restore-validator a v2 $(release_sha256 restore-validator)" \
    "install restore-validator current $(release_sha256 restore-validator current)" \
    "install api current $(release_sha256)"; do
    # shellcheck disable=SC2086
    run bash "$script" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done

  [ ! -s "$CALLS" ]
}

@test "a restore validator that does not verify leaves current where it was" {
  release restore-validator v2 'echo validator' foreign
  mkdir -p "$SERENO_ROOT/restore-validator/v1" && ln -s v1 "$SERENO_ROOT/restore-validator/current"

  run bash "$script" install restore-validator v2 "$(release_sha256 restore-validator)"

  [ "$status" -eq 3 ]
  [ "$(readlink "$SERENO_ROOT/restore-validator/current")" = v1 ]
  [ ! -e "$SERENO_ROOT/restore-validator/v2" ]
}

@test "canary installs the release and hands it to sereno-canary, whose exit status it returns" {
  export CANARY_EXIT=1

  run bash "$script" canary api v2 "$(release_sha256)"

  [ "$status" -eq 1 ]
  [ -x "$SERENO_ROOT/api/v2/api" ]
  grep -qx 'sereno-canary v2' "$CALLS"
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "canary refuses a release that does not verify, before sereno-canary runs" {
  release api v2 'echo v2' foreign

  run bash "$script" canary api v2 "$(release_sha256)"

  [ "$status" -eq 3 ]
  [ "$(grep -c '^sereno-canary' "$CALLS")" -eq 0 ]
}

@test "canary is for the API only" {
  run bash "$script" canary worker v2 "$(release_sha256)"

  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

@test "one deploy at a time: a second one exits 5 without touching anything" {
  export LOCKED=1

  run bash "$script" canary api v2 "$(release_sha256)"

  [ "$status" -eq 5 ]
  [ "$(grep -vc '^flock' "$CALLS")" -eq 0 ]
}

@test "a direct API deploy refuses while an interrupted canary is left" {
  echo "8081 8082" >"$CANARY_STATE"

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 1 ]
  [[ "$output" == *"sereno-deploy rollback api"* ]]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
}

@test "rollback hands an interrupted canary to sereno-canary rollback, under the deploy lock" {
  run bash "$script" rollback api

  [ "$status" -eq 0 ]
  [ "$(paste -sd' ' "$CALLS")" = "flock -n 9 sereno-canary rollback" ]
}

@test "rollback waits for no deploy and takes only the API" {
  run bash "$script" rollback worker
  [ "$status" -eq 2 ]
  run bash "$script" rollback
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]

  export LOCKED=1
  run bash "$script" rollback api
  [ "$status" -eq 5 ]
  [ "$(grep -c '^sereno-canary' "$CALLS")" -eq 0 ]
}

@test "an unsafe version is rejected before anything is downloaded" {
  run bash "$script" api ../v2 "$(release_sha256)"

  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

@test "a version named like a port or slot link is rejected" {
  for version in 8081 8082 a b 8081.new a.new; do
    run bash "$script" install api "$version" "$(release_sha256)"
    [ "$status" -eq 2 ] || { echo "accepted $version"; false; }
  done

  [ ! -s "$CALLS" ]
}

@test "an unknown mode or service is rejected" {
  run bash "$script" restart api v2 "$(release_sha256)"
  [ "$status" -eq 2 ]
  run bash "$script" web v2 "$(release_sha256)"
  [ "$status" -eq 2 ]

  [ ! -s "$CALLS" ]
}

@test "an installed version with other bytes is never overwritten" {
  mkdir -p "$SERENO_ROOT/api/v2"
  printf '#!/bin/sh\necho other\n' >"$SERENO_ROOT/api/v2/api"

  run bash "$script" api v2 "$(release_sha256)"

  [ "$status" -eq 4 ]
  grep -qx 'echo other' "$SERENO_ROOT/api/v2/api"
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "redeploying the same bytes switches back to that version without reinstalling" {
  run bash "$script" api v2 "$(release_sha256)"
  [ "$status" -eq 0 ]
  touch -t 202001010000 "$SERENO_ROOT/api/v1/api"
  release api v1 'echo v1'

  run bash "$script" api v1 "$(release_sha256 api v1)"

  [ "$status" -eq 0 ]
  [ "$(readlink "$SERENO_ROOT/api/8081")" = v1 ]
  [ "$(grep -c '^systemctl restart sereno-api@8081.service' "$CALLS")" -eq 2 ]
  [ -z "$(find "$SERENO_ROOT/api/v1/api" -newermt 2021-01-01)" ]
}

@test "migrate runs the installed version's migrations as migrator, with the API units' environment and sandbox" {
  chmod +x "$SERENO_ROOT/api/v1/api"

  run bash "$script" migrate api v1

  [ "$status" -eq 0 ]
  grep -qx 'flock -n 9' "$CALLS"
  line="$(grep "^systemd-run --quiet" "$CALLS")"
  [[ "$line" == "systemd-run --quiet --collect --wait --pipe --service-type=exec "* ]]
  [[ "$line" == *" --setenv=DATABASE_USER=migrator $SERENO_ROOT/api/v1/api migrate" ]]
  # The environment and the sandbox of sereno-api@.service, but no enclave socket: migrations need none.
  for property in DynamicUser=yes EnvironmentFile=/etc/sereno/env ProtectSystem=strict ProtectHome=yes PrivateTmp=yes \
    PrivateDevices=yes NoNewPrivileges=yes CapabilityBoundingSet= ProtectKernelTunables=yes ProtectControlGroups=yes \
    "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX" SystemCallArchitectures=native MemoryMax=512M; do
    [[ "$line" == *" --property=$property "* ]] || { echo "missing $property in: $line"; false; }
  done
  # The lock stays held while the migrations run.
  grep -qx 'systemd-run holds the deploy lock' "$CALLS"
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
  [ "$(grep -c '^aws' "$CALLS")" -eq 0 ]
}

@test "migrate returns the migrations' exit status" {
  chmod +x "$SERENO_ROOT/api/v1/api"
  export MIGRATE_EXIT=3

  run bash "$script" migrate api v1

  [ "$status" -eq 3 ]
  [ "$(grep -c '^systemd-run --quiet' "$CALLS")" -eq 1 ]
}

@test "migrate needs an installed API version and waits for no deploy" {
  chmod +x "$SERENO_ROOT/api/v1/api"

  run bash "$script" migrate api v2
  [ "$status" -eq 1 ]
  [[ "$output" == *"api v2 is not installed"* ]]
  [ "$(grep -c '^systemd-run' "$CALLS")" -eq 0 ]

  for args in "migrate worker v1" "migrate api" "migrate api ../v1" "migrate api 8081" "migrate api v1 extra"; do
    run bash "$script" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done

  export LOCKED=1
  run bash "$script" migrate api v1
  [ "$status" -eq 5 ]
  [ "$(grep -c '^systemd-run' "$CALLS")" -eq 0 ]
}

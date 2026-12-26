#!/usr/bin/env bats
# Runs sereno-restore-validator.sh against a fake systemd-run placed first on PATH.

setup() {
  script="$BATS_TEST_DIRNAME/../sereno-restore-validator.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export SERENO_ROOT="$BATS_TEST_TMPDIR/opt"
  export CALLS="$BATS_TEST_TMPDIR/calls"

  mkdir -p "$fakes" "$SERENO_ROOT/restore-validator/v1"
  printf '#!/bin/sh\n' >"$SERENO_ROOT/restore-validator/v1/restore-validator"
  chmod +x "$SERENO_ROOT/restore-validator/v1/restore-validator"
  ln -s v1 "$SERENO_ROOT/restore-validator/current"
  : >"$CALLS"
  # Runs the command as the transient unit would, with the exit status it gives (VALIDATOR_EXIT).
  cat >"$fakes/systemd-run" <<'FAKE'
#!/bin/sh
echo "systemd-run $*" >>"$CALLS"
exit "${VALIDATOR_EXIT:-0}"
FAKE
  chmod +x "$fakes/systemd-run"
  PATH="$fakes:$PATH"
}

@test "runs the installed validator on the job, with the services' environment, in the API units' sandbox" {
  run bash "$script" --job-id 5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B

  [ "$status" -eq 0 ]
  line="$(cat "$CALLS")"
  [[ "$line" == "systemd-run --quiet --collect --wait --pipe --service-type=exec "* ]]
  [[ "$line" == *" $SERENO_ROOT/restore-validator/current/restore-validator --job-id 5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B" ]]
  for property in DynamicUser=yes EnvironmentFile=/etc/sereno/env ProtectSystem=strict ProtectHome=yes PrivateTmp=yes \
    PrivateDevices=yes NoNewPrivileges=yes CapabilityBoundingSet= ProtectKernelTunables=yes ProtectControlGroups=yes \
    "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX" SystemCallArchitectures=native MemoryMax=256M; do
    [[ "$line" == *" --property=$property "* ]] || { echo "missing $property in: $line"; false; }
  done
}

@test "returns the validator's exit status, so Run Command shows a failed validation" {
  VALIDATOR_EXIT=1 run bash "$script" --job-id 5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B

  [ "$status" -eq 1 ]
}

@test "takes one job id and nothing else" {
  for args in "" "--job-id" "--job-id a b" "--job a" "--job-id a;reboot" "--job-id ../a"; do
    # shellcheck disable=SC2086
    run bash "$script" $args
    [ "$status" -eq 2 ] || { echo "accepted '$args'"; false; }
  done

  [ ! -s "$CALLS" ]
}

@test "without an installed validator it fails and runs nothing" {
  rm "$SERENO_ROOT/restore-validator/current"

  run bash "$script" --job-id 5A0B6E12-07F4-4F2C-9C40-7E1D2E3F4A5B

  [ "$status" -eq 1 ]
  [[ "$output" == *"not installed"* ]]
  [ ! -s "$CALLS" ]
}

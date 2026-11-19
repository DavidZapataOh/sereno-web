#!/usr/bin/env bats
# The pipeline's steps that reach the host and Grafana: host-id.sh, assert-grafana-ok.sh and
# canary-on-host.sh, against a fake aws that plays the host (fake-host.bash) and a fake curl that plays
# Grafana's rules API. Run Command goes through the real infra/scripts/ssm-run.sh.

bats_require_minimum_version 1.5.0

setup() {
  load fake-host
  deploy="$BATS_TEST_DIRNAME/.."
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  version=0123456789abcdef0123456789abcdef01234567
  sha256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
}

# --- host-id.sh ---

@test "host-id: prints the host's instance id from the environment's SSM parameter" {
  fake_host prod

  run --separate-stderr "$deploy/host-id.sh" prod

  [ "$status" -eq 0 ]
  [ "$output" = i-0123456789abcdef0 ]
  grep -qx 'aws ssm get-parameter --name /sereno/prod/host/instance_id --query Parameter.Value --output text' "$CALLS"
}

@test "host-id: an environment without a host exits 1" {
  fake_host staging
  export FAKE_NO_HOST=1

  run --separate-stderr "$deploy/host-id.sh" staging

  [ "$status" -eq 1 ]
  [ -z "$output" ]
  [[ "$stderr" == *"staging has no host"* ]]
}

@test "host-id: a parameter that holds no instance id exits 1" {
  fake_host prod
  export FAKE_INSTANCE_ID='i-0123; reboot'

  run --separate-stderr "$deploy/host-id.sh" prod

  [ "$status" -eq 1 ]
  [ -z "$output" ]
}

@test "host-id: only staging and prod" {
  fake_host prod

  for env in "" dev "prod staging"; do
    run "$deploy/host-id.sh" $env
    [ "$status" -eq 2 ] || { echo "accepted '$env'"; false; }
  done
  [ ! -s "$CALLS" ]
}

# --- assert-grafana-ok.sh ---

# Grafana's rules API: serves $RULES only to the read token, sent as a header on stdin; exits 28 (a
# timeout) with GRAFANA_DOWN.
grafana() {
  mkdir -p "$BATS_TEST_TMPDIR/bin"
  export CALLS="$BATS_TEST_TMPDIR/calls" RULES="$BATS_TEST_DIRNAME/fixtures/rules-normal.json"
  export GRAFANA_URL=https://example.grafana.net GRAFANA_READ_TOKEN=glsa_readtoken0123456789abcdef SERENO_ENV=prod
  : >"$CALLS"
  cat >"$BATS_TEST_TMPDIR/bin/curl" <<'EOF'
#!/usr/bin/env bash
echo "curl $*" >>"$CALLS"
[ -z "${GRAFANA_DOWN:-}" ] || exit 28
[ "$*" = "-fsS --max-time 10 --retry 2 --retry-all-errors -K - $GRAFANA_URL/api/prometheus/grafana/api/v1/rules" ] || exit 7
grep -qx 'header = "Authorization: Bearer glsa_readtoken0123456789abcdef"' || exit 22
cat "$RULES"
EOF
  chmod +x "$BATS_TEST_TMPDIR/bin/curl"
  PATH="$BATS_TEST_TMPDIR/bin:$PATH"
}

@test "grafana gate: normal rules pass, the token only on stdin" {
  grafana

  run "$deploy/assert-grafana-ok.sh" unverified-figures api-down

  [ "$status" -eq 0 ]
  [ "$(grep -c readtoken "$CALLS")" -eq 0 ]
}

@test "grafana gate: no data passes" {
  grafana
  export RULES="$fixtures/rules-nodata.json"

  run "$deploy/assert-grafana-ok.sh" unverified-figures api-down

  [ "$status" -eq 0 ]
}

@test "grafana gate: a firing rule fails and is named" {
  grafana
  export RULES="$fixtures/rules-firing.json"

  run --separate-stderr "$deploy/assert-grafana-ok.sh" unverified-figures api-down

  [ "$status" -eq 1 ]
  [[ "$stderr" == *"api-down: state firing"* ]]
  [[ "$stderr" != *"unverified-figures"* ]]
}

@test "grafana gate: only the environment's rules count" {
  grafana
  export RULES="$fixtures/rules-firing.json" SERENO_ENV=staging

  run "$deploy/assert-grafana-ok.sh" unverified-figures api-down

  [ "$status" -eq 0 ]
}

@test "grafana gate: a rule that does not exist fails" {
  grafana

  run --separate-stderr "$deploy/assert-grafana-ok.sh" api-down no-such-rule

  [ "$status" -eq 1 ]
  [[ "$stderr" == *"no-such-rule: no such rule in prod"* ]]
}

@test "grafana gate: Grafana unreachable fails closed" {
  grafana
  export GRAFANA_DOWN=1

  run --separate-stderr "$deploy/assert-grafana-ok.sh" unverified-figures api-down

  [ "$status" -eq 1 ]
  [[ "$stderr" == *"could not be read"* ]]
}

@test "grafana gate: refuses without rules, a token fit for a header, or its settings" {
  grafana

  run "$deploy/assert-grafana-ok.sh"
  [ "$status" -eq 2 ]
  for unset in GRAFANA_URL GRAFANA_READ_TOKEN SERENO_ENV; do
    run env -u "$unset" "$deploy/assert-grafana-ok.sh" api-down
    [ "$status" -eq 2 ] || { echo "ran without $unset"; false; }
  done
  GRAFANA_READ_TOKEN='abc" -o /tmp/x "0123456789' run "$deploy/assert-grafana-ok.sh" api-down
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

# --- canary-on-host.sh ---

# The host answers sereno-deploy canary with $CANARY_INVOCATION (a recorded GetCommandInvocation), or with
# $CANARY_RESULT on stdout and exit 1 (0 for PROMOTED); any other command, a rollback included, succeeds
# unless ROLLBACK_EXIT says otherwise.
canary_host() {
  fake_host prod
  cat >"$FAKE_RUN" <<'EOF'
#!/usr/bin/env bash
case "$1" in
  "sereno-deploy canary api "*)
    if [ -n "${CANARY_INVOCATION:-}" ]; then cat "$CANARY_INVOCATION"; exit; fi
    code=1
    [ "$(jq -r .status "$CANARY_RESULT" 2>/dev/null)" != PROMOTED ] || code=0
    fake-invocation "$code" "$CANARY_RESULT" "sereno-canary: the canary's log" ;;
  "sereno-deploy rollback api") fake-invocation "${ROLLBACK_EXIT:-0}" /dev/null "sereno-canary: all traffic is back on 8081" ;;
  *) fake-invocation 0 ;;
esac
EOF
  chmod +x "$FAKE_RUN"
}

@test "canary on host: PROMOTED passes, with the result on stdout" {
  canary_host
  export CANARY_RESULT="$fixtures/canary-promoted.json"

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 0 ]
  [ "$output" = "$(jq -c . "$CANARY_RESULT")" ]
  [ "$(cat "$COMMANDS")" = "sereno-deploy canary api $version $sha256" ]
}

@test "canary on host: ROLLED_BACK JSON fails the job" {
  canary_host
  export CANARY_INVOCATION="$fixtures/get-command-invocation-rolled-back.json"

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLED_BACK" and .rollback_seconds == 187' <<<"$output"
  # The canary rolled back itself; nothing else is sent.
  [ "$(wc -l <"$COMMANDS")" -eq 1 ]
  [[ "$stderr" == *"20 % of the new release's requests got a 5xx"* ]]
}

@test "canary on host: ROLLBACK_FAILED fails the job and needs a person" {
  canary_host
  jq -c '.status = "ROLLBACK_FAILED" | .rollback_seconds = null' "$fixtures/canary-rolled-back.json" >"$BATS_TEST_TMPDIR/result.json"
  export CANARY_RESULT="$BATS_TEST_TMPDIR/result.json"

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 1 ]
  jq -e '.status == "ROLLBACK_FAILED"' <<<"$output"
  [ "$(wc -l <"$COMMANDS")" -eq 1 ]
}

@test "canary on host: the Run Command gets 45 minutes" {
  canary_host
  export CANARY_RESULT="$fixtures/canary-promoted.json"
  cat >"$BATS_TEST_TMPDIR/run-timeout" <<'EOF'
#!/usr/bin/env bash
echo "$2" >>"$FAKE_STATE/timeouts"
exec "$FAKE_RUN.real" "$@"
EOF
  mv "$FAKE_RUN" "$FAKE_RUN.real" && mv "$BATS_TEST_TMPDIR/run-timeout" "$FAKE_RUN" && chmod +x "$FAKE_RUN"

  run "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 0 ]
  [ "$(cat "$FAKE_STATE/timeouts")" -ge 2700 ]
}

@test "canary on host: no result runs sereno-deploy rollback api, and still fails" {
  canary_host
  printf 'cut short {"status":"PROM' >"$BATS_TEST_TMPDIR/killed.out"
  export CANARY_RESULT="$BATS_TEST_TMPDIR/killed.out"

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 1 ]
  jq -e '.status == "NO_RESULT" and .rollback == "done"' <<<"$output"
  [ "$(sed -n 2p "$COMMANDS")" = "sereno-deploy rollback api" ]
}

@test "canary on host: a rollback that fails after no result is reported" {
  canary_host
  : >"$BATS_TEST_TMPDIR/empty.out"
  export CANARY_RESULT="$BATS_TEST_TMPDIR/empty.out" ROLLBACK_EXIT=1

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 1 ]
  jq -e '.status == "NO_RESULT" and .rollback == "failed"' <<<"$output"
}

@test "canary on host: a host that cannot run commands is not rolled back" {
  canary_host
  export FAKE_INSTANCE_STATE=stopped

  run --separate-stderr "$deploy/canary-on-host.sh" prod "$version" "$sha256"

  [ "$status" -eq 1 ]
  jq -e '.status == "NO_RESULT" and .rollback == "skipped"' <<<"$output"
  [ ! -s "$COMMANDS" ]
}

@test "canary on host: refuses bad arguments before reaching the host" {
  canary_host

  for args in "prod $version" "dev $version $sha256" "prod v1;reboot $sha256" "prod $version ABC"; do
    run "$deploy/canary-on-host.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done
  [ ! -s "$CALLS" ]
}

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

@test "host-id: warnings aws writes on stderr never reach the id" {
  fake_host prod
  export FAKE_STDERR="WARNING: your credentials expire soon"

  run --separate-stderr "$deploy/host-id.sh" prod

  [ "$status" -eq 0 ]
  [ "$output" = i-0123456789abcdef0 ]
  [[ "$stderr" == *"credentials expire soon"* ]]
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

# --- changed-services.sh ---

# A repository whose first commit holds the API (no worker yet) and a file in each of its inputs; $base is that
# commit.
repo() {
  git init -q "$BATS_TEST_TMPDIR/repo"
  cd "$BATS_TEST_TMPDIR/repo"
  git config user.email t@example.com && git config user.name t
  mkdir -p services/api crates/store docs
  touch services/api/Cargo.toml services/api/main.rs crates/store/lib.rs Cargo.lock docs/a.md
  git add -A && git commit -qm base
  base="$(git rev-parse HEAD)"
}

# change <path>: commits a change to <path>.
change() {
  mkdir -p "$(dirname "$1")" && echo "$RANDOM" >>"$1" && git add -A && git commit -qm "change $1"
}

changes() {
  run --separate-stderr "$deploy/changed-services.sh" "$@"
}

@test "changes: a service whose inputs changed since its deployed commit ships" {
  repo
  for path in services/api/main.rs crates/store/lib.rs Cargo.lock Cargo.toml rust-toolchain.toml infra/build/al2023.Dockerfile infra/host/build-release.sh; do
    git reset -q --hard "$base"
    change "$path"
    changes HEAD "api=$base" "worker=$base"
    [ "${lines[0]}" = "api=true" ] || { echo "$path: $output"; false; }
  done
}

@test "changes: changes outside a service's inputs leave it alone" {
  repo
  change docs/a.md
  change infra/host/Caddyfile

  changes HEAD "api=$base" "worker=$base"

  [ "$status" -eq 0 ]
  [ "${lines[0]}" = "api=false" ]
  [[ "$stderr" == *"api: nothing to ship since $base"* ]]
}

@test "changes: first run, nothing deployed yet: the service ships" {
  repo
  change docs/a.md

  changes HEAD api=none worker=none

  [ "${lines[0]}" = "api=true" ]
  [[ "$stderr" == *"api: never deployed"* ]]
}

# The deployed commit moves only when a release is promoted: a run that skipped the service, or failed,
# leaves it, so the next run still sees every change since.
@test "changes: after a skipped or failed run, the next one still ships what that run did not" {
  repo
  change services/api/main.rs
  change docs/a.md

  changes HEAD "api=$base" "worker=$base"

  [ "${lines[0]}" = "api=true" ]
}

@test "changes: a promoted release whose comment failed is not shipped again" {
  repo
  change services/api/main.rs
  promoted="$(git rev-parse HEAD)"
  change docs/a.md

  changes HEAD "api=$promoted" "worker=$promoted"

  [ "${lines[0]}" = "api=false" ]
}

@test "changes: a re-run of a run older than the deployed commit ships nothing and says so" {
  repo
  change services/api/main.rs
  old="$(git rev-parse HEAD)"
  change services/api/main.rs
  deployed="$(git rev-parse HEAD)"

  changes "$old" "api=$deployed" "worker=$deployed"

  [ "$status" -eq 0 ]
  [ "${lines[0]}" = "api=false" ]
  [[ "$stderr" == *"api: not shipped: $old does not descend from the deployed $deployed"* ]]

  # A deployed commit this history does not have is no ancestor either.
  changes HEAD api=0123456789abcdef0123456789abcdef01234567 worker=none
  [ "${lines[0]}" = "api=false" ]
}

@test "changes: the worker ships only once its service exists, then as the API does" {
  repo
  change crates/store/lib.rs

  changes HEAD "api=$base" "worker=$base"

  [ "$status" -eq 0 ]
  [ "$output" = "$(printf 'api=true\nworker=false')" ]
  [[ "$stderr" == *"worker: not shipped: HEAD has no services/worker"* ]]

  change services/worker/Cargo.toml
  changes HEAD "api=$base" "worker=$base"
  [ "$output" = "$(printf 'api=true\nworker=true')" ]

  # Nothing of the worker's changed since its deployed commit: only the API's own code moved.
  worker="$(git rev-parse HEAD)"
  change services/api/main.rs
  changes HEAD "api=$base" "worker=$worker"
  [ "$output" = "$(printf 'api=true\nworker=false')" ]
  change services/worker/src/main.rs
  changes HEAD "api=$base" "worker=$worker"
  [ "$output" = "$(printf 'api=true\nworker=true')" ]
}

@test "changes: the same commit again ships nothing" {
  repo

  changes HEAD "api=$base" "worker=$base"

  [ "${lines[0]}" = "api=false" ]
}

@test "changes: every service needs its deployed commit, and nothing else is accepted" {
  repo

  for args in "HEAD" "HEAD api=none" "HEAD api= worker=none" "HEAD api=main worker=none" "HEAD api=none worker=none web=none" "HEAD web=none worker=none"; do
    run "$deploy/changed-services.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done
}

@test "changes: the workflow triggers on exactly the services' inputs" {
  workflow="$BATS_TEST_DIRNAME/../../../.github/workflows/deploy-prod.yml"
  triggers="$(awk '/^    paths:/ {on=1; next} on && /^      - / {print $2; next} on {exit}' "$workflow" | sort)"
  inputs="$(SERVICE_INPUTS=1 "$deploy/changed-services.sh" | sort -u)"
  [ -n "$triggers" ]
  [ "$triggers" = "$inputs" ]
}

# --- deployed-commit.sh ---

@test "deployed commit: get prints the parameter's commit, none while there is none" {
  fake_host prod
  export FAKE_DEPLOYED=0123456789abcdef0123456789abcdef01234567
  run --separate-stderr "$deploy/deployed-commit.sh" get prod api
  [ "$status" -eq 0 ]
  [ "$output" = "$FAKE_DEPLOYED" ]
  grep -qx 'aws ssm get-parameter --name /sereno/prod/deployed/api --query Parameter.Value --output text' "$CALLS"

  export FAKE_DEPLOYED=none
  run --separate-stderr "$deploy/deployed-commit.sh" get prod api
  [ "$output" = none ]

  export FAKE_DEPLOYED=missing
  run --separate-stderr "$deploy/deployed-commit.sh" get prod api
  [ "$status" -eq 0 ]
  [ "$output" = none ]
}

@test "deployed commit: a value that is no commit fails" {
  fake_host prod
  export FAKE_DEPLOYED='main; rm -rf /'
  run --separate-stderr "$deploy/deployed-commit.sh" get prod api
  [ "$status" -eq 1 ]
  [ -z "$output" ]
}

@test "deployed commit: set writes the commit over the parameter" {
  fake_host prod
  run "$deploy/deployed-commit.sh" set prod api 0123456789abcdef0123456789abcdef01234567
  [ "$status" -eq 0 ]
  grep -qx 'aws ssm put-parameter --name /sereno/prod/deployed/api --value 0123456789abcdef0123456789abcdef01234567 --type String --overwrite' "$CALLS"
}

@test "deployed commit: the worker has its own" {
  fake_host prod
  export FAKE_DEPLOYED_WORKER=0123456789abcdef0123456789abcdef01234567
  run --separate-stderr "$deploy/deployed-commit.sh" get prod worker
  [ "$status" -eq 0 ] && [ "$output" = "$FAKE_DEPLOYED_WORKER" ]
  run "$deploy/deployed-commit.sh" set prod worker 89abcdef0123456789abcdef0123456789abcdef
  [ "$status" -eq 0 ]
  grep -qx 'aws ssm put-parameter --name /sereno/prod/deployed/worker --value 89abcdef0123456789abcdef0123456789abcdef --type String --overwrite' "$CALLS"
}

@test "deployed commit: refuses bad arguments" {
  fake_host prod
  for args in "get prod" "get dev api" "get prod web" "set prod api" "set prod api abc" "set prod web 0123456789abcdef0123456789abcdef01234567" "put prod api 0123456789abcdef0123456789abcdef01234567"; do
    run "$deploy/deployed-commit.sh" $args
    [ "$status" -eq 2 ] || { echo "accepted $args"; false; }
  done
  [ ! -s "$CALLS" ]
}

# --- deploy-outcome.sh ---

outcome() {
  local canary="$1"
  shift
  printf '%s' "$canary" >"$BATS_TEST_TMPDIR/canary.json"
  "$deploy/deploy-outcome.sh" "$BATS_TEST_TMPDIR/canary.json" "$@"
}

ok_until() {
  local stage outcomes=() failed="$1"
  for stage in checkout release credentials gate install migrate canary record; do
    if [ "$stage" = "$failed" ]; then outcomes+=("$stage=failure"); failed=past
    elif [ "$failed" = past ]; then outcomes+=("$stage=skipped")
    else outcomes+=("$stage=success"); fi
  done
  printf "%s\n" "${outcomes[@]}"
}

@test "outcome: a promoted release names no failed stage and needs no one" {
  run outcome "$(jq -c . "$fixtures/canary-promoted.json")" $(ok_until none) rollback=skipped

  [ "$status" -eq 0 ]
  jq -e '.failed_stage == null and .status == "PROMOTED" and .needs_person == false' <<<"$output"
}

@test "outcome: the first stage that did not succeed is the failed one" {
  for stage in checkout release credentials gate install migrate; do
    run outcome "" $(ok_until "$stage") rollback=skipped
    jq -e --arg stage "$stage" '.failed_stage == $stage and .status == null and .needs_person == false' <<<"$output" ||
      { echo "$stage: $output"; false; }
  done
}

@test "outcome: a rolled-back canary failed at the canary and needs no one" {
  run outcome "$(jq -c . "$fixtures/canary-rolled-back.json")" $(ok_until canary) rollback=skipped

  jq -e '.failed_stage == "canary" and .status == "ROLLED_BACK" and .needs_person == false' <<<"$output"
}

@test "outcome: ROLLBACK_FAILED needs a person" {
  run outcome '{"status":"ROLLBACK_FAILED"}' $(ok_until canary) rollback=skipped

  jq -e '.status == "ROLLBACK_FAILED" and .needs_person == true' <<<"$output"
}

@test "outcome: no result needs a person only when its rollback failed" {
  run outcome '{"status":"NO_RESULT","rollback":"failed"}' $(ok_until canary) rollback=skipped
  jq -e '.needs_person == true' <<<"$output"

  run outcome '{"status":"NO_RESULT","rollback":"done"}' $(ok_until canary) rollback=skipped
  jq -e '.needs_person == false' <<<"$output"
}

@test "outcome: a canary step cut short needs a person unless the rollback step finished it" {
  run outcome "" $(ok_until canary) rollback=failure
  jq -e '.failed_stage == "canary" and .status == null and .needs_person == true' <<<"$output"

  run outcome "" $(ok_until canary) rollback=success
  jq -e '.needs_person == false' <<<"$output"

  run outcome 'cut {"sta' $(ok_until canary) rollback=cancelled
  jq -e '.needs_person == true' <<<"$output"
}

@test "outcome: a promoted release whose commit was not recorded failed at record" {
  run outcome "$(jq -c . "$fixtures/canary-promoted.json")" $(ok_until record) rollback=skipped

  jq -e '.failed_stage == "record" and .status == "PROMOTED" and .needs_person == false' <<<"$output"
}

@test "outcome: the worker's stages count in the order given, its rollout as the result" {
  stages=(checkout=success release=success credentials=success gate=success slot=success install=success)
  run outcome "$(jq -c '.status = "PROMOTED"' "$fixtures/canary-promoted.json")" "${stages[@]}" rollout=success record=success retire=failure rollback=skipped
  jq -e '.failed_stage == "retire" and .status == "PROMOTED" and .needs_person == false' <<<"$output"

  run outcome '{"status":"ROLLED_BACK","stranded":0}' "${stages[@]}" rollout=failure record=skipped retire=skipped rollback=success
  jq -e '.failed_stage == "rollout" and .status == "ROLLED_BACK" and .needs_person == false' <<<"$output"

  run outcome '{"status":"ROLLBACK_FAILED"}' "${stages[@]}" rollout=failure record=skipped retire=skipped rollback=success
  jq -e '.needs_person == true' <<<"$output"

  # Cut short, and the step that finishes it failed too.
  run outcome "" "${stages[@]}" rollout=cancelled record=skipped retire=skipped rollback=failure
  jq -e '.failed_stage == "rollout" and .status == null and .needs_person == true' <<<"$output"

  run outcome "" checkout=success release=success credentials=success gate=success slot=failure install=skipped rollout=skipped record=skipped retire=skipped rollback=skipped
  jq -e '.failed_stage == "slot" and .needs_person == false' <<<"$output"
}

@test "outcome: a rolled-back rollout needs a person while workflows stay pinned to it, or may" {
  stages=(checkout=success release=success credentials=success gate=success slot=success install=success rollout=failure record=skipped retire=skipped)
  run outcome '{"status":"ROLLED_BACK","stranded":2}' "${stages[@]}" rollback=success
  jq -e '.needs_person == true and .stranded == 2' <<<"$output"

  run outcome '{"status":"ROLLED_BACK","stranded":null}' "${stages[@]}" rollback=success
  jq -e '.needs_person == true and has("stranded") and .stranded == null' <<<"$output"

  run outcome '{"status":"ROLLED_BACK","stranded":0}' "${stages[@]}" rollback=success
  jq -e '.needs_person == false and .stranded == 0' <<<"$output"

  # The rollback step's own result, after the rollout was cut short, counts the same way.
  printf '%s\n' 'cut sho' '{"status":"ROLLED_BACK","finished_by":"rollback","stranded":1}' >"$BATS_TEST_TMPDIR/rollout.json"
  run "$deploy/deploy-outcome.sh" "$BATS_TEST_TMPDIR/rollout.json" "${stages[@]}" rollback=success
  jq -e '.needs_person == true and .stranded == 1 and .status == "ROLLED_BACK"' <<<"$output"

  # The API's canary has no such count.
  run outcome "$(jq -c . "$fixtures/canary-rolled-back.json")" $(ok_until canary) rollback=skipped
  jq -e 'has("stranded") | not' <<<"$output"
}

@test "outcome: a rollout cut short that its rollback found promoted is promoted, not failed" {
  printf '%s\n' 'cut sho' '{"status":"PROMOTED","build_id":"x","slot":"b","finished_by":"rollback"}' >"$BATS_TEST_TMPDIR/rollout.json"
  run "$deploy/deploy-outcome.sh" "$BATS_TEST_TMPDIR/rollout.json" checkout=success release=success credentials=success \
    gate=success slot=success install=success rollout=cancelled record=success retire=success rollback=success
  jq -e '.failed_stage == null and .status == "PROMOTED" and .needs_person == false' <<<"$output"
}

@test "outcome: refuses unknown stages or outcomes" {
  run outcome "" release=success bogus=success
  [ "$status" -eq 2 ]
  run outcome "" release=maybe
  [ "$status" -eq 2 ]
}

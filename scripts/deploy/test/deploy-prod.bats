#!/usr/bin/env bats
# deploy-prod.yml's jobs run as a runner would (run-job.rb): steps in order in an empty workspace that only
# its checkout fills, against the fake host (fake-host.bash) and a fake gh. Also the limits and permissions
# the workflow promises, read from the YAML.

bats_require_minimum_version 1.5.0

setup() {
  load fake-host
  fake_host prod
  root="$(cd "$BATS_TEST_DIRNAME/../../.." && pwd)"
  workflow="$root/.github/workflows/deploy-prod.yml"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  export RUNNER_TEMP="$BATS_TEST_TMPDIR/runner" GITHUB_STEP_SUMMARY="$BATS_TEST_TMPDIR/summary"
  export GITHUB_SHA=0123456789abcdef0123456789abcdef01234567 GITHUB_REPOSITORY=DavidZapataOh/sereno-web
  export CANARY_RESULT="$fixtures/canary-promoted.json" FAKE_PR=42
  workspace="$BATS_TEST_TMPDIR/workspace"
  mkdir -p "$RUNNER_TEMP" "$workspace"
  : >"$GITHUB_STEP_SUMMARY"

  # The host: the canary answers $CANARY_RESULT and the worker's rollout $ROLLOUT_RESULT (exit 1 unless
  # PROMOTED); a rollback exits $ROLLBACK_EXIT; free-slot prints $FREE_SLOT (fails when empty); anything else
  # succeeds.
  export ROLLOUT_RESULT="$fixtures/rollout-promoted.json" FREE_SLOT=b
  cat >"$FAKE_RUN" <<'EOF'
#!/usr/bin/env bash
promoted() { [ "$(jq -r .status "$1" 2>/dev/null)" = PROMOTED ]; }
case "$1" in
  "sereno-deploy canary api "*) if promoted "$CANARY_RESULT"; then fake-invocation 0 "$CANARY_RESULT"; else fake-invocation 1 "$CANARY_RESULT"; fi ;;
  "sereno-deploy rollback api") fake-invocation "${ROLLBACK_EXIT:-0}" ;;
  "sereno-deploy migrate api "*) fake-invocation "${MIGRATE_EXIT:-0}" ;;
  "sereno-worker-rollout rollback") fake-invocation "${ROLLBACK_EXIT:-0}" "${ROLLBACK_RESULT:-/dev/null}" ;;
  "sereno-worker-rollout free-slot")
    if [ -n "$FREE_SLOT" ]; then echo "$FREE_SLOT" >"$BATS_TEST_TMPDIR/slot.out"; fake-invocation 0 "$BATS_TEST_TMPDIR/slot.out"
    else fake-invocation 1 /dev/null "sereno-worker-rollout: no slot is free"; fi ;;
  "sereno-worker-rollout retire") fake-invocation 0 ;;
  "sereno-worker-rollout "*) if promoted "$ROLLOUT_RESULT"; then fake-invocation 0 "$ROLLOUT_RESULT"; else fake-invocation 1 "$ROLLOUT_RESULT"; fi ;;
  *) fake-invocation 0 ;;
esac
EOF
  # GitHub: the commit's merged pull request is $FAKE_PR; a comment fails with COMMENT_FAILS.
  cat >"$fakes/gh" <<'EOF'
#!/usr/bin/env bash
printf 'gh %s\n' "$*" >>"$CALLS"
case "$1 $2" in
  "api repos/DavidZapataOh/sereno-web/commits/0123456789abcdef0123456789abcdef01234567/pulls") echo "$FAKE_PR" ;;
  "pr comment") [ -z "${COMMENT_FAILS:-}" ] || exit 1; cp "${@: -1}" "$BATS_TEST_TMPDIR/comment.md" ;;
  "issue create") printf '%s\n' "$@" >"$BATS_TEST_TMPDIR/issue" ;;
  *) exit 1 ;;
esac
EOF
  chmod +x "$FAKE_RUN" "$fakes/gh"
}

# context <release result> [fake json]: the job's context, as GitHub would fill it.
context() {
  jq -n --arg result "$1" --argjson fake "${2:-{\}}" --arg sha "$GITHUB_SHA" '{
    needs: (["release-api", "release-worker", "release-restore-validator"] | map({key: ., value: {result: $result, outputs: (if $result == "success" then {version: $sha, sha256: ("a" * 64)} else {} end)}}) | from_entries),
    vars: {AWS_ACCOUNT_ID_PROD: "111111111111", GRAFANA_URL: "https://example.grafana.net"},
    secrets: {GRAFANA_ALERTING_READ_TOKEN: "glsa_readtoken0123456789abcdef"},
    github: {token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "7"},
    fake: $fake
  }' >"$BATS_TEST_TMPDIR/context.json"
}

# Grafana: the rules all pass.
grafana_ok() {
  cat >"$fakes/curl" <<EOF
#!/usr/bin/env bash
cat "$fixtures/rules-normal.json"
EOF
  chmod +x "$fakes/curl"
}

# job <name>: runs it; $output is the step outcomes, as JSON.
job() {
  run --separate-stderr ruby "$BATS_TEST_DIRNAME/run-job.rb" "$workflow" "$1" "$BATS_TEST_TMPDIR/context.json" "$workspace"
  echo "$stderr" >"$BATS_TEST_TMPDIR/log"
  [ "$status" -eq 0 ] || { cat "$BATS_TEST_TMPDIR/log"; false; }
}

outcome() { jq -r --arg step "$1" '.[$step]' <<<"$output"; }

@test "api: a promoted release is recorded as deployed and commented" {
  context success
  grafana_ok

  job api

  [ "$(outcome canary)" = success ] && [ "$(outcome record)" = success ]
  grep -qx "aws ssm put-parameter --name /sereno/prod/deployed/api --value $GITHUB_SHA --type String --overwrite" "$CALLS"
  grep -qF "Deploy of api \`$GITHUB_SHA\` to prod: **PROMOTED**" "$BATS_TEST_TMPDIR/comment.md"
}

@test "api: the restore validator of the same commit is installed once the migrations succeeded" {
  context success
  grafana_ok

  job api

  [ "$(outcome validator)" = success ]
  validator="sereno-deploy install restore-validator $GITHUB_SHA $(printf 'a%.0s' {1..64})"
  [ "$(grep -n -x -e "sereno-deploy migrate api $GITHUB_SHA" -e "$validator" "$COMMANDS" | cut -d: -f2-)" = \
    "$(printf '%s\n' "sereno-deploy migrate api $GITHUB_SHA" "$validator")" ]
  jq -e '.failed_stage == null' "$RUNNER_TEMP/outcome.json"
}

@test "api: a rolled-back canary still installs the validator, since the migrations stay" {
  context success
  grafana_ok
  export CANARY_RESULT="$fixtures/canary-rolled-back.json"

  job api

  [ "$(outcome canary)" = failure ] && [ "$(outcome validator)" = success ]
  grep -qx "sereno-deploy install restore-validator $GITHUB_SHA $(printf 'a%.0s' {1..64})" "$COMMANDS"
}

@test "api: failed migrations install no validator" {
  context success
  grafana_ok
  export MIGRATE_EXIT=1

  job api

  [ "$(outcome migrate)" = failure ] && [ "$(outcome validator)" = skipped ]
  [ "$(grep -c 'restore-validator' "$COMMANDS")" -eq 0 ]
}

@test "api: a validator that was not released fails at its own stage, after the API was recorded" {
  jq -n '{result: "failure", outputs: {}}' >"$BATS_TEST_TMPDIR/failed.json"
  context success
  jq --slurpfile failed "$BATS_TEST_TMPDIR/failed.json" '.needs["release-restore-validator"] = $failed[0]' \
    "$BATS_TEST_TMPDIR/context.json" >"$BATS_TEST_TMPDIR/context.new" && mv "$BATS_TEST_TMPDIR/context.new" "$BATS_TEST_TMPDIR/context.json"
  grafana_ok

  job api

  [ "$(outcome record)" = success ] && [ "$(outcome validator)" = failure ]
  [ "$(grep -c 'restore-validator' "$COMMANDS")" -eq 0 ]
  jq -e '.failed_stage == "validator" and .needs_person == false' "$RUNNER_TEMP/outcome.json"
}

@test "api: a failed release, in a workspace only the checkout fills, still comments the stage" {
  context failure
  [ -z "$(ls -A "$workspace")" ]

  job api

  [ "$(outcome checkout)" = success ] && [ "$(outcome release)" = failure ] && [ "$(outcome credentials)" = skipped ]
  [ "$(outcome outcome)" = success ] && [ "$(outcome 'Comment on the pull request')" = success ]
  grep -qF "Deploy of api \`$GITHUB_SHA\` to prod failed at **release** ([run](https://github.com/DavidZapataOh/sereno-web/actions/runs/7))." "$BATS_TEST_TMPDIR/comment.md"
  [ "$(grep -c 'put-parameter' "$CALLS")" -eq 0 ]
}

@test "api: credentials that cannot be assumed are named" {
  context success '{"credentials": "failure"}'

  job api

  grep -qF 'to prod failed at **credentials**' "$BATS_TEST_TMPDIR/comment.md"
}

@test "api: a rolled-back canary is not recorded and needs no one" {
  context success
  grafana_ok
  export CANARY_RESULT="$fixtures/canary-rolled-back.json"

  job api

  [ "$(outcome canary)" = failure ] && [ "$(outcome record)" = skipped ] && [ "$(outcome rollback)" = success ]
  [ "$(grep -c 'put-parameter' "$CALLS")" -eq 0 ]
  # The canary rolled back itself; the rollback step sends nothing.
  [ "$(grep -c 'sereno-deploy rollback api' "$COMMANDS")" -eq 0 ]
  grep -qF 'failed at **canary** (canary: ROLLED_BACK)' "$BATS_TEST_TMPDIR/comment.md"
  jq -e '.needs_person == false' "$RUNNER_TEMP/outcome.json"
}

@test "api: a promoted release whose comment fails stays recorded" {
  context success
  grafana_ok
  export COMMENT_FAILS=1

  job api

  [ "$(outcome record)" = success ] && [ "$(outcome 'Comment on the pull request')" = failure ]
  grep -qx "aws ssm put-parameter --name /sereno/prod/deployed/api --value $GITHUB_SHA --type String --overwrite" "$CALLS"
}

@test "api: no result and a rollback that fails needs a person" {
  context success
  grafana_ok
  printf 'cut short' >"$BATS_TEST_TMPDIR/cut.out"
  export CANARY_RESULT="$BATS_TEST_TMPDIR/cut.out" ROLLBACK_EXIT=1

  job api

  jq -e '.status == "NO_RESULT" and .needs_person == true and .failed_stage == "canary"' "$RUNNER_TEMP/outcome.json"
  grep -qF 'an issue is open for it' "$BATS_TEST_TMPDIR/comment.md"
}

@test "worker: takes the free slot, installs there, rolls out, records the deployed commit and retires drained slots" {
  context success
  grafana_ok

  job worker

  for step in slot install rollout record retire; do [ "$(outcome "$step")" = success ] || { echo "$step"; false; }; done
  [ "$(outcome rollback)" = skipped ]
  [ "$(cat "$COMMANDS")" = "$(printf '%s\n' "sereno-worker-rollout free-slot" "sereno-deploy worker b $GITHUB_SHA $(printf 'a%.0s' {1..64})" \
    "sereno-worker-rollout $GITHUB_SHA b" "sereno-worker-rollout retire")" ]
  grep -qx "aws ssm put-parameter --name /sereno/prod/deployed/worker --value $GITHUB_SHA --type String --overwrite" "$CALLS"
  grep -qF "Deploy of worker \`$GITHUB_SHA\` to prod: **PROMOTED**" "$BATS_TEST_TMPDIR/comment.md"
}

@test "worker: the gate needs unverified-figures and api-down; the rollout judges the worker's own rule by build" {
  context success
  cat >"$fakes/curl" <<EOF
#!/usr/bin/env bash
cat "$fixtures/rules-worker-v1-firing.json"
EOF
  chmod +x "$fakes/curl"
  job worker
  [ "$(outcome gate)" = success ]

  cat >"$fakes/curl" <<EOF
#!/usr/bin/env bash
cat "$fixtures/rules-firing.json"
EOF
  : >"$COMMANDS"
  job worker
  [ "$(outcome gate)" = failure ] && [ "$(outcome slot)" = skipped ]
  [ ! -s "$COMMANDS" ]
}

@test "worker: a rolled-back rollout that stranded no workflow is not recorded, retires nothing and needs no one" {
  context success
  grafana_ok
  export ROLLOUT_RESULT="$BATS_TEST_TMPDIR/rolled-back.json"
  jq -c '.stranded = 0' "$fixtures/rollout-rolled-back.json" >"$ROLLOUT_RESULT"

  job worker

  [ "$(outcome rollout)" = failure ] && [ "$(outcome record)" = skipped ] && [ "$(outcome retire)" = skipped ]
  [ "$(outcome rollback)" = success ]
  [ "$(grep -c 'put-parameter' "$CALLS")" -eq 0 ]
  [ "$(grep -c 'sereno-worker-rollout rollback' "$COMMANDS")" -eq 0 ]
  grep -qF 'failed at **rollout** (rollout: ROLLED_BACK)' "$BATS_TEST_TMPDIR/comment.md"
  jq -e '.needs_person == false' "$RUNNER_TEMP/outcome.json"
}

@test "worker: a rolled-back rollout that left workflows pinned to it needs a person, who learns how many" {
  context success
  grafana_ok
  export ROLLOUT_RESULT="$fixtures/rollout-rolled-back.json"

  job worker

  jq -e '.needs_person == true and .stranded == 2' "$RUNNER_TEMP/outcome.json"
  grep -qF '2 workflows started on this build stay pinned to it without a worker' "$BATS_TEST_TMPDIR/comment.md"
  grep -qF 'infra/README.md, "Stranded workflows"' "$BATS_TEST_TMPDIR/comment.md"
}

@test "worker: no free slot installs nothing and names the stage" {
  context success
  grafana_ok
  export FREE_SLOT=

  job worker

  [ "$(outcome slot)" = failure ] && [ "$(outcome install)" = skipped ]
  [ "$(cat "$COMMANDS")" = "sereno-worker-rollout free-slot" ]
  grep -qF 'to prod failed at **slot**' "$BATS_TEST_TMPDIR/comment.md"
}

@test "worker: a rollout cut short is finished on the host, and needs a person when that fails" {
  context success
  grafana_ok
  printf 'cut short' >"$BATS_TEST_TMPDIR/cut.out"
  echo '{"status":"ROLLED_BACK","build_id":"x","slot":"b","finished_by":"rollback","stranded":0}' >"$BATS_TEST_TMPDIR/finished.json"
  export ROLLOUT_RESULT="$BATS_TEST_TMPDIR/cut.out" ROLLBACK_RESULT="$BATS_TEST_TMPDIR/finished.json"

  job worker
  [ "$(outcome rollback)" = success ]
  grep -qx 'sereno-worker-rollout rollback' "$COMMANDS"
  # The rollback's own result is the rollout's.
  jq -e '.failed_stage == "rollout" and .status == "ROLLED_BACK" and .stranded == 0 and .needs_person == false' "$RUNNER_TEMP/outcome.json"

  export ROLLBACK_EXIT=1 ROLLBACK_RESULT=/dev/null
  : >"$COMMANDS"
  job worker
  [ "$(outcome rollback)" = failure ]
  jq -e '.needs_person == true' "$RUNNER_TEMP/outcome.json"
  grep -qF 'an issue is open for it' "$BATS_TEST_TMPDIR/comment.md"
}

@test "worker: a rollout cut short after its switch is recorded, retires drained slots and is commented promoted" {
  context success
  grafana_ok
  printf 'cut short' >"$BATS_TEST_TMPDIR/cut.out"
  echo "{\"status\":\"PROMOTED\",\"build_id\":\"$GITHUB_SHA\",\"slot\":\"b\",\"finished_by\":\"rollback\"}" >"$BATS_TEST_TMPDIR/finished.json"
  export ROLLOUT_RESULT="$BATS_TEST_TMPDIR/cut.out" ROLLBACK_RESULT="$BATS_TEST_TMPDIR/finished.json"

  job worker

  [ "$(outcome rollout)" = failure ] && [ "$(outcome rollback)" = success ]
  [ "$(outcome record)" = success ] && [ "$(outcome retire)" = success ]
  grep -qx "aws ssm put-parameter --name /sereno/prod/deployed/worker --value $GITHUB_SHA --type String --overwrite" "$CALLS"
  grep -qx 'sereno-worker-rollout retire' "$COMMANDS"
  grep -qF "Deploy of worker \`$GITHUB_SHA\` to prod: **PROMOTED**" "$BATS_TEST_TMPDIR/comment.md"
  jq -e '.failed_stage == null and .needs_person == false' "$RUNNER_TEMP/outcome.json"
}

@test "worker: a rolled-back rollout records nothing even after its rollback step ran" {
  context success
  grafana_ok
  printf 'cut short' >"$BATS_TEST_TMPDIR/cut.out"
  echo '{"status":"ROLLED_BACK","build_id":"x","slot":"b","finished_by":"rollback","stranded":0}' >"$BATS_TEST_TMPDIR/finished.json"
  export ROLLOUT_RESULT="$BATS_TEST_TMPDIR/cut.out" ROLLBACK_RESULT="$BATS_TEST_TMPDIR/finished.json"

  job worker

  [ "$(outcome record)" = skipped ] && [ "$(outcome retire)" = skipped ]
  [ "$(grep -c 'put-parameter' "$CALLS")" -eq 0 ]
}

@test "alert: the worker's issue names the status, the commit and the run" {
  jq -n '{needs: {worker: {outputs: {status: "ROLLBACK_FAILED", stranded: ""}}}, github: {token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "7"}}' \
    >"$BATS_TEST_TMPDIR/context.json"

  job alert-worker

  grep -qx 'Prod worker deploy of 0123456 needs a person' "$BATS_TEST_TMPDIR/issue"
  grep -qF "ended ROLLBACK_FAILED" "$BATS_TEST_TMPDIR/issue"
  grep -qF "sereno-worker-rollout rollback" "$BATS_TEST_TMPDIR/issue"
}

@test "alert: the worker's issue names the stranded workflows and the reset runbook" {
  for stranded in 3 unknown; do
    jq -n --arg stranded "$stranded" '{needs: {worker: {outputs: {status: "ROLLED_BACK", stranded: $stranded}}}, github: {token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "7"}}' \
      >"$BATS_TEST_TMPDIR/context.json"
    job alert-worker
    grep -qF "Workflows pinned to it without a worker: $stranded." "$BATS_TEST_TMPDIR/issue"
    grep -qF 'infra/README.md, "Stranded workflows"' "$BATS_TEST_TMPDIR/issue"
  done
}

@test "changes: ships what changed since the deployed commit, skips a stale re-run, and says why" {
  git -C "$workspace" init -q && git -C "$workspace" config user.email t@example.com && git -C "$workspace" config user.name t
  mkdir -p "$workspace/docs" "$workspace/services/api" && touch "$workspace/docs/a" "$workspace/services/api/Cargo.toml"
  git -C "$workspace" add -A && git -C "$workspace" commit -qm a
  export FAKE_DEPLOYED="$(git -C "$workspace" rev-parse HEAD)"
  touch "$workspace/services/api/x"
  git -C "$workspace" add services && git -C "$workspace" commit -qm b
  export GITHUB_SHA="$(git -C "$workspace" rev-parse HEAD)"
  context success

  job changes
  [ "$(outcome changes)" = success ]
  grep -qF "api: changed since the deployed $FAKE_DEPLOYED; shipping" "$GITHUB_STEP_SUMMARY"

  # The same run again, after its release was promoted: nothing to ship.
  export FAKE_DEPLOYED="$GITHUB_SHA" GITHUB_SHA="$FAKE_DEPLOYED"
  job changes
  grep -qF "api: not shipped: $GITHUB_SHA does not descend from the deployed $FAKE_DEPLOYED" "$GITHUB_STEP_SUMMARY"
}

@test "alert: the issue names the status, the commit and the run, nothing else" {
  jq -n '{needs: {api: {outputs: {status: "ROLLBACK_FAILED"}}}, github: {token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "7"}}' \
    >"$BATS_TEST_TMPDIR/context.json"

  job alert-api

  grep -qx 'Prod API deploy of 0123456 needs a person' "$BATS_TEST_TMPDIR/issue"
  grep -qF "ended ROLLBACK_FAILED and was not rolled back" "$BATS_TEST_TMPDIR/issue"
  grep -qF "Run: https://github.com/DavidZapataOh/sereno-web/actions/runs/7" "$BATS_TEST_TMPDIR/issue"
}

yaml() { ruby -ryaml -e "w = YAML.load_file(ARGV[0]); puts($1)" "${2:-$workflow}"; }

@test "workflow: checkout first, the canary 50 minutes or more, and a job limit over every step's" {
  [ "$(yaml 'w["jobs"]["api"]["steps"][0]["uses"].split("@").first')" = actions/checkout ]
  [ "$(yaml 'w["jobs"]["api"]["steps"].find { |s| s["id"] == "canary" }["timeout-minutes"]')" -ge 50 ]
  steps="$(yaml 'w["jobs"]["api"]["steps"].sum { |s| s["timeout-minutes"] || 0 }')"
  [ "$(yaml 'w["jobs"]["api"]["timeout-minutes"]')" -ge $((steps + 5)) ]
}

@test "workflow: the restore validator is released with the API, from the same run, and installed by its job" {
  [ "$(yaml 'Array(w["jobs"]["api"]["needs"]).sort.join(",")')" = changes,release-api,release-restore-validator ]
  [ "$(yaml 'Array(w["jobs"]["release-restore-validator"]["needs"]).join(",")')" = changes ]
  [ "$(yaml 'w["jobs"]["release-restore-validator"]["if"]')" = "needs.changes.outputs.api == 'true'" ]
  [ "$(yaml 'w["jobs"]["release-restore-validator"]["with"]["service"]')" = restore-validator ]
  [ "$(yaml 'w["jobs"]["release-restore-validator"]["uses"]')" = ./.github/workflows/release.yml ]
}

@test "workflow: only the alert jobs may open issues" {
  [ "$(yaml 'w["jobs"].select { |_, j| (j["permissions"] || {}).key?("issues") }.keys.join(",")')" = alert-api,alert-worker ]
  [ "$(yaml 'w["jobs"]["alert-api"]["permissions"].keys.join(",")')" = issues ]
  [ "$(yaml 'w["jobs"]["alert-worker"]["permissions"].keys.join(",")')" = issues ]
}

@test "workflow: the worker ships after the API, never beside it, from a release its histories replay on" {
  [ "$(yaml 'Array(w["jobs"]["worker"]["needs"]).sort.join(",")')" = api,changes,release-worker ]
  [[ "$(yaml 'w["jobs"]["worker"]["if"]')" == *"needs.api.outputs.needs_person != 'true'"* ]]
  # Not on a schema older than the one it was built with.
  [[ "$(yaml 'w["jobs"]["worker"]["if"]')" == *"(needs.api.result == 'skipped' || needs.api.outputs.migrated == 'true')"* ]]
  [ "$(yaml 'w["jobs"]["api"]["outputs"]["migrated"]')" = "\${{ steps.migrate.outcome == 'success' }}" ]
  [ "$(yaml 'Array(w["jobs"]["release-worker"]["needs"]).sort.join(",")')" = changes,replay-worker ]
  [ "$(yaml 'w["jobs"]["release-worker"]["with"]["service"]')" = worker ]
  [ "$(yaml 'w["jobs"]["replay-worker"]["steps"].map { |s| s["run"] }.compact.last')" = "cargo nextest run -p worker --test replay" ]
  [ "$(yaml 'w["jobs"]["worker"]["steps"][0]["uses"].split("@").first')" = actions/checkout ]
  steps="$(yaml 'w["jobs"]["worker"]["steps"].sum { |s| s["timeout-minutes"] || 0 }')"
  [ "$(yaml 'w["jobs"]["worker"]["timeout-minutes"]')" -ge $((steps + 5)) ]
  # The rollout's Run Command (20 minutes) ends before its step does, so the step after always gets its turn.
  [ "$(yaml 'w["jobs"]["worker"]["steps"].find { |s| s["id"] == "rollout" }["timeout-minutes"]')" -ge 35 ]
  [[ "$(yaml 'w["jobs"]["worker"]["steps"].find { |s| s["id"] == "rollout" }["run"]')" == *' 1800 '* ]]
  [ "$(yaml 'w["jobs"]["replay-worker"]["runs-on"]')" = ubuntu-24.04 ]
  [ "$(yaml 'w["concurrency"]["group"]')" = deploy-prod ] && [ "$(yaml 'w["concurrency"]["cancel-in-progress"]')" = false ]
}

@test "workflows: no job on a single-CPU runner may need more than the 15 minutes GitHub gives it" {
  # https://docs.github.com/en/actions/reference/runners/github-hosted-runners: a job on a single-CPU runner
  # (ubuntu-slim) is ended at 15 minutes; one without timeout-minutes may run for GitHub's default 360.
  run ruby -ryaml -e '
    # Some workflows use aliases, which load_file refuses since Psych 4.
    load = YAML.respond_to?(:unsafe_load_file) ? :unsafe_load_file : :load_file
    Dir[File.join(ARGV[0], ".github/workflows/*.yml")].sort.each do |file|
      (YAML.public_send(load, file)["jobs"] || {}).each do |name, job|
        next unless job["runs-on"] == "ubuntu-slim"
        minutes = job["timeout-minutes"] || 360
        puts "#{File.basename(file)} #{name}: #{minutes} minutes" if !minutes.is_a?(Integer) || minutes > 15
      end
    end' "$root"
  [ "$status" -eq 0 ]
  [ -z "$output" ] || { echo "$output"; false; }
}

@test "drill: staging comes up only once the drill build exists" {
  [ "$(yaml 'Array(w["jobs"]["up"]["needs"]).join(",")' "$root/.github/workflows/canary-drill.yml")" = release ]
}

@test "drill: the canary drill outlasts the 15 minutes a single-CPU runner allows, so it runs on Arm with oha for Arm" {
  canary="$root/.github/workflows/canary-drill.yml"
  [ "$(yaml 'w["jobs"]["drill"]["runs-on"]' "$canary")" = ubuntu-24.04-arm ]
  [ "$(yaml 'w["jobs"]["drill"]["timeout-minutes"]' "$canary")" -gt 15 ]
  install="$(yaml 'w["jobs"]["drill"]["steps"].find { |s| s["name"] == "Install oha" }["run"]' "$canary")"
  [[ "$install" == *"https://github.com/hatoo/oha/releases/download/v1.16.0/oha-linux-arm64"* ]]
  [[ "$install" == *'99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39  $RUNNER_TEMP/bin/oha" | sha256sum -c -'* ]]
}

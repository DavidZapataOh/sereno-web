#!/usr/bin/env bats
# rollback-web.sh against a fake Vercel REST API and Grafana rules API (fake-vercel.bash): when it rolls the web's
# production back, and every case where it must not.

bats_require_minimum_version 1.5.0

setup() {
  load fake-vercel
  fake_vercel
  script="$BATS_TEST_DIRNAME/../rollback-web.sh"
  fixtures="$BATS_TEST_DIRNAME/fixtures"
  # dpl_bad went live 20 minutes ago; dpl_prev served before it, dpl_old before that.
  vercel_project dpl_bad 1200
  vercel_candidates dpl_bad:1300 dpl_prev:90000 dpl_old:200000
  export FIRED_AT
  FIRED_AT="$(ago 300)"
}

roll_back() {
  run --separate-stderr "$script" "$@"
  echo "$stderr" >"$BATS_TEST_TMPDIR/stderr"
}

field() { jq -r "$1" <<<"$output"; }
rollbacks() { grep -c '^POST ' "$CALLS" || true; }

@test "a deploy inside the burn window that Grafana confirms is rolled back to the one before it" {
  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = ROLLED_BACK ]
  [ "$(field .from.id)" = dpl_bad ] && [ "$(field .to.id)" = dpl_prev ]
  [ "$(field .to.url)" = https://sereno-dpl_prev.vercel.app ]
  grep -q '^POST https://api.vercel.com/v1/projects/prj_sereno/rollback/dpl_prev?teamId=team_sereno&description=' "$CALLS"
  [ "$(rollbacks)" -eq 1 ]
  # Read back like `vercel rollback status`: the project's last alias request.
  [ "$(grep -c '^GET https://api.vercel.com/v9/projects/prj_sereno?rollbackInfo=true' "$CALLS")" -ge 2 ]
}

@test "the alert must be firing in Grafana: a dispatch alone changes nothing" {
  export FAKE_RULES="$fixtures/rules-web-burn-normal.json"

  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"not firing"* ]]
  [ "$(rollbacks)" -eq 0 ]
  # Grafana is asked before Vercel.
  [ "$(grep -c 'api.vercel.com' "$CALLS")" -eq 0 ]
}

@test "Grafana unreachable leaves production as it is" {
  export FAKE_GRAFANA_DOWN=1

  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"Grafana"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "a repeat while production is rolled back does not roll back further" {
  vercel_project dpl_prev 600 "{\"type\":\"rollback\",\"fromDeploymentId\":\"dpl_bad\",\"toDeploymentId\":\"dpl_prev\",\"jobStatus\":\"succeeded\",\"requestedAt\":$((($(date +%s) - 600) * 1000))}"

  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"already rolled back"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "a rollback or promotion still running is left alone" {
  vercel_project dpl_bad 1200 "{\"type\":\"promote\",\"fromDeploymentId\":\"dpl_prev\",\"toDeploymentId\":\"dpl_bad\",\"jobStatus\":\"in-progress\",\"requestedAt\":$((($(date +%s) - 20) * 1000))}"

  roll_back prod prj_sereno

  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"still running"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "a deploy older than the burn window did not cause the burn" {
  vercel_project dpl_bad $((7 * 3600))
  vercel_candidates dpl_bad:$((7 * 3600 + 100)) dpl_prev:90000

  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"before the burn window"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "the window ends when the burn started, not when the dispatch arrived" {
  # Live 7 h ago, 5 h before the alert fired: inside the 6 h before the burn started.
  vercel_project dpl_bad $((7 * 3600))
  vercel_candidates dpl_bad:$((7 * 3600 + 100)) dpl_prev:90000
  FIRED_AT="$(ago $((2 * 3600)))"

  roll_back prod prj_sereno

  [ "$(field .status)" = ROLLED_BACK ]
}

@test "a deploy after the burn started did not cause it" {
  vercel_project dpl_bad 3600
  FIRED_AT="$(ago $((3 * 3600)))"

  roll_back prod prj_sereno

  [ "$status" -eq 0 ]
  [ "$(field .status)" = NOT_ROLLED_BACK ]
  [[ "$(field .reason)" == *"after the burn started"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "without the alert's start the window ends now" {
  FIRED_AT=""

  roll_back prod prj_sereno

  [ "$(field .status)" = ROLLED_BACK ]
}

@test "a deployment promoted by hand rolls back to the one it replaced" {
  # dpl_fix was promoted over dpl_prev, after dpl_bad had been rolled back: dpl_bad is newer than dpl_prev but
  # never the target.
  vercel_project dpl_fix 600 "{\"type\":\"promote\",\"fromDeploymentId\":\"dpl_prev\",\"toDeploymentId\":\"dpl_fix\",\"jobStatus\":\"succeeded\",\"requestedAt\":$((($(date +%s) - 600) * 1000))}"
  vercel_candidates dpl_fix:700 dpl_bad:5000 dpl_prev:90000

  roll_back prod prj_sereno

  [ "$(field .status)" = ROLLED_BACK ]
  [ "$(field .from.id)" = dpl_fix ] && [ "$(field .to.id)" = dpl_prev ]
}

@test "no earlier deployment to roll back to fails" {
  vercel_candidates dpl_bad:1300

  roll_back prod prj_sereno

  [ "$status" -eq 1 ]
  [ "$(field .status)" = FAILED ]
  [[ "$(field .reason)" == *"no earlier production deployment"* ]]
  [ "$(rollbacks)" -eq 0 ]
}

@test "a rollback Vercel refuses fails with its reason" {
  export FAKE_ROLLBACK_HTTP=409

  roll_back prod prj_sereno

  [ "$status" -eq 1 ]
  [ "$(field .status)" = FAILED ]
  [[ "$(field .reason)" == *"HTTP 409"*"already in progress"* ]]
}

@test "a rollback whose job fails is a failure" {
  export FAKE_JOB_STATUS=failed

  roll_back prod prj_sereno

  [ "$status" -eq 1 ]
  [ "$(field .status)" = FAILED ]
  [[ "$(field .reason)" == *"failed"* ]]
}

@test "a project Vercel does not show fails" {
  export VERCEL_TOKEN=vercel_wrong_token_0123456789

  roll_back prod prj_sereno

  [ "$status" -eq 1 ]
  [ "$(field .status)" = FAILED ]
  [ "$(rollbacks)" -eq 0 ]
}

@test "a drill rolls back its own project without asking Grafana" {
  export FAKE_RULES="$fixtures/rules-web-burn-normal.json"
  jq '.id = "prj_drill" | .name = "sereno-drill"' "$FAKE_VERCEL/project.json" >"$BATS_TEST_TMPDIR/p" && mv "$BATS_TEST_TMPDIR/p" "$FAKE_VERCEL/project.json"

  roll_back drill prj_drill

  [ "$status" -eq 0 ]
  [ "$(field .status)" = ROLLED_BACK ]
  grep -q '^POST https://api.vercel.com/v1/projects/prj_drill/rollback/dpl_prev?' "$CALLS"
  [ "$(grep -c grafana "$CALLS")" -eq 0 ]
}

@test "a drill never touches the production project, by id or by name" {
  roll_back drill prj_sereno
  [ "$status" -eq 2 ]
  roll_back drill sereno
  [ "$status" -eq 2 ]
  [ "$(rollbacks)" -eq 0 ]
}

@test "no token reaches curl's argv or the output" {
  roll_back prod prj_sereno

  [ "$(field .status)" = ROLLED_BACK ]
  ! grep -q -e "$FAKE_VERCEL_TOKEN" -e "$FAKE_GRAFANA_TOKEN" "$CURL_ARGV"
  ! grep -q -e "$FAKE_VERCEL_TOKEN" -e "$FAKE_GRAFANA_TOKEN" <<<"$output$(cat "$BATS_TEST_TMPDIR/stderr")"
}

@test "bad arguments and settings" {
  roll_back prod
  [ "$status" -eq 2 ]
  roll_back rollback prj_sereno
  [ "$status" -eq 2 ]
  roll_back prod 'prj_sereno?x=1'
  [ "$status" -eq 2 ]
  VERCEL_TEAM_ID="" roll_back prod prj_sereno
  [ "$status" -eq 2 ]
  GRAFANA_READ_TOKEN="" roll_back prod prj_sereno
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

# The workflow's rollback job, run as a runner would (run-job.rb), with a fake gh: an open issue numbered
# $FAKE_OPEN_ISSUE, or none.
workflow_job() {
  export RUNNER_TEMP="$BATS_TEST_TMPDIR/runner" GITHUB_STEP_SUMMARY="$BATS_TEST_TMPDIR/summary"
  export GITHUB_REPOSITORY=DavidZapataOh/sereno-web
  mkdir -p "$RUNNER_TEMP" "$BATS_TEST_TMPDIR/workspace"
  : >"$GITHUB_STEP_SUMMARY"
  cat >"$fakes/gh" <<'FAKE'
#!/usr/bin/env bash
printf 'gh %s\n' "$*" >>"$CALLS"
arg() { local name="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$name" ] && { echo "$2"; return; }; shift; done; }
case "$1 $2" in
  "issue list") echo "${FAKE_OPEN_ISSUE:-}" ;;
  "issue comment") cp "$(arg --body-file "$@")" "$BATS_TEST_TMPDIR/comment.md" ;;
  "issue create") arg --title "$@" >"$BATS_TEST_TMPDIR/issue-title" && cp "$(arg --body-file "$@")" "$BATS_TEST_TMPDIR/issue.md" ;;
  *) exit 1 ;;
esac
FAKE
  chmod +x "$fakes/gh"
  # $1: the event's action (empty for workflow_dispatch); $2: inputs, as JSON.
  jq -n --arg action "$1" --argjson inputs "${2:-{\}}" --arg fired "$FIRED_AT" --arg vt "$FAKE_VERCEL_TOKEN" --arg gt "$FAKE_GRAFANA_TOKEN" '{
    github: {event: {action: $action, client_payload: (if $action == "" then {} else {alert: "SLO Fast Burn", fired_at: $fired, url: "https://example.grafana.net/alerting/grafana/web/view"} end)},
      token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "9"},
    inputs: ({project: "", fired_at: ""} + $inputs),
    vars: {VERCEL_TEAM_ID: "team_sereno", VERCEL_PROJECT_ID: "prj_sereno", GRAFANA_URL: "https://example.grafana.net"},
    secrets: {VERCEL_API_TOKEN: $vt, GRAFANA_ALERTING_READ_TOKEN: $gt}
  }' >"$BATS_TEST_TMPDIR/context.json"
  run --separate-stderr ruby "$BATS_TEST_DIRNAME/run-job.rb" "$BATS_TEST_DIRNAME/../../../.github/workflows/rollback-web.yml" rollback \
    "$BATS_TEST_TMPDIR/context.json" "$BATS_TEST_TMPDIR/workspace"
  echo "$stderr" >"$BATS_TEST_TMPDIR/log"
  [ "$status" -eq 0 ] || { cat "$BATS_TEST_TMPDIR/log"; false; }
}

outcome() { jq -r --arg step "$1" '.[$step]' <<<"$output"; }

@test "workflow: a rollback opens the issue that says how deploys resume" {
  workflow_job web-slo-fast-burn

  [ "$(outcome rollback)" = success ] && [ "$(outcome Report)" = success ]
  [ "$(cat "$BATS_TEST_TMPDIR/issue-title")" = "Web SLO fast burn in prod" ]
  grep -qF 'Rolled back: `dpl_bad`' "$BATS_TEST_TMPDIR/issue.md"
  grep -qF 'vercel promote' "$BATS_TEST_TMPDIR/issue.md"
  grep -qF 'Alert: https://example.grafana.net/alerting/grafana/web/view (fired ' "$BATS_TEST_TMPDIR/issue.md"
  grep -qF 'Run: https://github.com/DavidZapataOh/sereno-web/actions/runs/9' "$BATS_TEST_TMPDIR/issue.md"
}

@test "workflow: a repeat comments on the open issue and rolls nothing back" {
  vercel_project dpl_prev 600 "{\"type\":\"rollback\",\"fromDeploymentId\":\"dpl_bad\",\"toDeploymentId\":\"dpl_prev\",\"jobStatus\":\"succeeded\",\"requestedAt\":$((($(date +%s) - 600) * 1000))}"
  export FAKE_OPEN_ISSUE=12

  workflow_job web-slo-fast-burn

  [ "$(outcome rollback)" = success ]
  [ "$(rollbacks)" -eq 0 ]
  grep -q '^gh issue comment 12 ' "$CALLS"
  ! grep -q '^gh issue create' "$CALLS"
  grep -qF 'Production was not rolled back: production is already rolled back to dpl_prev' "$BATS_TEST_TMPDIR/comment.md"
}

@test "workflow: a failed rollback fails the job and asks for a hand rollback" {
  export FAKE_ROLLBACK_HTTP=409

  workflow_job web-slo-fast-burn

  [ "$(outcome rollback)" = failure ] && [ "$(outcome Report)" = success ]
  grep -qF 'rolling production back failed' "$BATS_TEST_TMPDIR/issue.md"
  grep -qF 'Instant Rollback' "$BATS_TEST_TMPDIR/issue.md"
}

@test "workflow: a drill rolls back its project, times it and opens no issue" {
  jq '.id = "prj_drill" | .name = "sereno-drill"' "$FAKE_VERCEL/project.json" >"$BATS_TEST_TMPDIR/p" && mv "$BATS_TEST_TMPDIR/p" "$FAKE_VERCEL/project.json"

  workflow_job "" "{\"project\": \"prj_drill\", \"fired_at\": \"$(ago 40)\"}"

  [ "$(outcome rollback)" = success ]
  grep -q '^POST https://api.vercel.com/v1/projects/prj_drill/rollback/dpl_prev?' "$CALLS"
  ! grep -q '^gh ' "$CALLS"
  grep -qE '^Drill on prj_drill: ROLLED_BACK \(.*\), done (4[0-9]) s after the alert fired$' "$GITHUB_STEP_SUMMARY"
}

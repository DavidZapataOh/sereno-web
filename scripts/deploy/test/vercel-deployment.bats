#!/usr/bin/env bats
# vercel-deployment.sh against a fake Vercel REST API (fake-vercel.bash): production-checks.yml learns what to test
# from Vercel, never from the dispatch alone.

bats_require_minimum_version 1.5.0

setup() {
  load fake-vercel
  fake_vercel
  script="$BATS_TEST_DIRNAME/../vercel-deployment.sh"
  sha=0123456789abcdef0123456789abcdef01234567
}

# deployment <id> <target> [project] [state] [sha]: what GET /v13/deployments/<id> answers.
deployment() {
  jq -n --arg id "$1" --arg target "$2" --arg project "${3:-prj_sereno}" --arg state "${4:-READY}" --arg sha "${5-$sha}" '{
    id: $id, url: "sereno-\($id).vercel.app", projectId: $project, readyState: $state, readySubstate: "STAGED",
    target: (if $target == "preview" then null else $target end), meta: ({githubCommitRef: "main"} + if $sha == "" then {} else {githubCommitSha: $sha} end)
  }' >"$FAKE_VERCEL/deployment-$1.json"
}

@test "a production deployment of the project" {
  deployment dpl_new production

  run --separate-stderr "$script" dpl_new

  [ "$status" -eq 0 ]
  [ "$output" = "url=https://sereno-dpl_new.vercel.app
sha=$sha
environment=production" ]
  grep -qx 'GET https://api.vercel.com/v13/deployments/dpl_new?teamId=team_sereno' "$CALLS"
}

@test "a preview deployment" {
  deployment dpl_pr preview

  run --separate-stderr "$script" dpl_pr

  [ "$status" -eq 0 ]
  [[ "$output" == *"environment=preview" ]]
}

@test "another project's deployment is refused" {
  deployment dpl_other production prj_other

  run --separate-stderr "$script" dpl_other

  [ "$status" -eq 1 ]
  [ -z "$output" ]
}

@test "a deployment that is not ready, unknown or without a commit is refused" {
  deployment dpl_building production prj_sereno BUILDING
  deployment dpl_cli production prj_sereno READY ""

  run --separate-stderr "$script" dpl_building
  [ "$status" -eq 1 ]
  run --separate-stderr "$script" dpl_missing
  [ "$status" -eq 1 ]
  run --separate-stderr "$script" dpl_cli
  [ "$status" -eq 1 ]
}

@test "bad arguments never reach Vercel, and the token never reaches argv" {
  run --separate-stderr "$script" 'dpl_x?teamId=team_other'
  [ "$status" -eq 2 ]
  run --separate-stderr "$script"
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
  deployment dpl_new production
  run --separate-stderr "$script" dpl_new
  ! grep -q "$FAKE_VERCEL_TOKEN" "$CURL_ARGV"
}

# production-checks.yml's job $1, run as a runner would (run-job.rb), with a fake gh that logs each status set.
# $2: the needs context, as JSON.
checks_job() {
  export RUNNER_TEMP="$BATS_TEST_TMPDIR/runner" GITHUB_REPOSITORY=DavidZapataOh/sereno-web
  mkdir -p "$RUNNER_TEMP" "$BATS_TEST_TMPDIR/workspace"
  cat >"$fakes/gh" <<'FAKE'
#!/usr/bin/env bash
[ "$1 $2" != "issue create" ] || { printf '%s\n' "$@" >"$BATS_TEST_TMPDIR/issue"; exit 0; }
[ "$1 $2" != "issue list" ] || { echo "${FAKE_OPEN_ISSUE:-}"; exit 0; }
[ "$1 $2" != "issue comment" ] || { printf '%s\n' "$@" >"$BATS_TEST_TMPDIR/comment"; exit 0; }
[ "$1 $2" = "api --silent" ] || exit 1
state="" context=""
while [ $# -gt 0 ]; do
  case "$1" in -f) case "$2" in state=*) state="${2#state=}" ;; context=*) context="${2#context=}" ;; esac; shift 2 ;; *) shift ;; esac
done
printf '%s|%s\n' "$context" "$state" >>"$BATS_TEST_TMPDIR/statuses"
FAKE
  chmod +x "$fakes/gh"
  : >"$BATS_TEST_TMPDIR/statuses"
  jq -n --arg vt "$FAKE_VERCEL_TOKEN" --argjson needs "${2:-{\}}" --arg sha "$sha" --arg environment "${3:-production}" '{
    github: {event: {action: "vercel.deployment.ready", client_payload: {id: "dpl_new", url: "https://attacker.example",
      environment: $environment, project: {id: "prj_sereno", name: "sereno"}, git: {sha: $sha, ref: "main"}}},
      token: "ghs_test", server_url: "https://github.com", repository: "DavidZapataOh/sereno-web", run_id: "5"},
    needs: $needs,
    vars: {VERCEL_TEAM_ID: "team_sereno", VERCEL_PROJECT_ID: "prj_sereno"}, secrets: {VERCEL_API_TOKEN: $vt}
  }' >"$BATS_TEST_TMPDIR/context.json"
  run --separate-stderr ruby "$BATS_TEST_DIRNAME/run-job.rb" "$BATS_TEST_DIRNAME/../../../.github/workflows/production-checks.yml" "$1" \
    "$BATS_TEST_TMPDIR/context.json" "$BATS_TEST_TMPDIR/workspace"
  [ "$status" -eq 0 ] || { echo "$stderr"; false; }
}

@test "checks: the deployment comes from Vercel, not the payload, and both checks start pending" {
  deployment dpl_new production

  checks_job deployment

  grep -qx "url=https://sereno-dpl_new.vercel.app" <<<"$stderr"
  [ "$(cat "$BATS_TEST_TMPDIR/statuses")" = "Vercel - sereno: lighthouse|pending
Vercel - sereno: e2e|pending" ]
}

@test "checks: a preview only gets its own lighthouse status" {
  deployment dpl_new preview

  checks_job deployment

  [ "$(cat "$BATS_TEST_TMPDIR/statuses")" = "Vercel - sereno: lighthouse (preview)|pending" ]
}

@test "checks: the report fails every check that did not succeed" {
  checks_job report '{"deployment": {"result": "success", "outputs": {"sha": "'"$sha"'", "environment": "production"}},
    "lighthouse": {"result": "success"}, "e2e": {"result": "cancelled"}}'

  [ "$(cat "$BATS_TEST_TMPDIR/statuses")" = "Vercel - sereno: lighthouse|success
Vercel - sereno: e2e|failure" ]
}

@test "checks: checks that could not run are errored, and production opens an issue" {
  checks_job broken '{}' production

  [ "$(cat "$BATS_TEST_TMPDIR/statuses")" = "Vercel - sereno: lighthouse|error
Vercel - sereno: e2e|error" ]
  grep -qx "Deployment Checks of 0123456 could not run" "$BATS_TEST_TMPDIR/issue"
}

@test "checks: a preview that could not be checked is errored without an issue" {
  checks_job broken '{}' preview

  [ "$(cat "$BATS_TEST_TMPDIR/statuses")" = "Vercel - sereno: lighthouse (preview)|error" ]
  [ ! -e "$BATS_TEST_TMPDIR/issue" ]
}

@test "checks: a re-run that still cannot check comments on the open issue instead of opening another" {
  export FAKE_OPEN_ISSUE=31

  checks_job broken '{}' production

  [ ! -e "$BATS_TEST_TMPDIR/issue" ]
  grep -qx 31 "$BATS_TEST_TMPDIR/comment"
}

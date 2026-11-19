#!/usr/bin/env bats
# rollback-issue.sh: the issue rollback-web.yml opens after rolling the web's production back.

bats_require_minimum_version 1.5.0

setup() {
  script="$BATS_TEST_DIRNAME/../rollback-issue.sh"
}

@test "issue body tells how to re-enable production auto-assignment" {
  run scripts/deploy/rollback-issue.sh "https://grafana/alert/1" "2026-11-16T07:00:00Z" "dpl_prev" "dpl_bad"
  [[ "$output" == *"vercel promote"* ]] && [[ "$output" == *"https://grafana/alert/1"* ]] && [[ "$output" == *"dpl_bad"* ]]
}

@test "names the deployment now serving and when the alert fired" {
  run "$script" "https://example.grafana.net/alerting/grafana/abc/view" "2026-11-16T07:00:00.123Z" "dpl_prev" "dpl_bad"

  [ "$status" -eq 0 ]
  [[ "$output" == *"Rolled back: \`dpl_bad\`"* ]]
  [[ "$output" == *"Now serving: \`dpl_prev\`"* ]]
  [[ "$output" == *"fired 2026-11-16T07:00:00.123Z"* ]]
  [[ "$output" == *"auto-assignment of production domains"* ]]
}

@test "a payload without the alert's link or start reads unknown" {
  run "$script" "" "" "dpl_prev" "dpl_bad"

  [ "$status" -eq 0 ]
  [[ "$output" == *"Alert: unknown (fired unknown)"* ]]
}

@test "values that are not a link or a time are never echoed" {
  run "$script" 'javascript:alert(1)' '<img src=x>' "dpl_prev" "dpl_bad"

  [ "$status" -eq 0 ]
  [[ "$output" != *javascript* ]] && [[ "$output" != *"<img"* ]]
  [[ "$output" == *"Alert: unknown (fired unknown)"* ]]
}

@test "deployments must be Vercel deployment ids" {
  run "$script" "https://grafana/alert/1" "" 'dpl_prev`; rm' "dpl_bad"
  [ "$status" -eq 2 ]
  run "$script" "https://grafana/alert/1" "" "dpl_prev"
  [ "$status" -eq 2 ]
}

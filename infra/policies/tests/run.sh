#!/usr/bin/env bash
# Runs the custom checkov checks against fixtures that must fail and code that must pass.
set -uo pipefail
cd "$(dirname "$0")/../../.." || exit 1

command -v checkov >/dev/null || { echo "checkov is not on PATH; install it (pipx install checkov==3.4.2) and run again." >&2; exit 2; }

policies="infra/policies"
fixtures="$policies/tests/fixtures"
out="$(mktemp)"
err="$(mktemp)"
trap 'rm -f "$out" "$err"' EXIT

passed=0
failed=0

# expect <name> <check> <exit code> <sorted failing resources, space separated> <checkov scope args...>
expect() {
  local name="$1" check="$2" want_code="$3" want_failed="$4"
  shift 4
  checkov "$@" --framework terraform --external-checks-dir "$policies" --check "$check" \
    --compact -o json >"$out" 2>"$err"
  local code=$?
  local got_failed got_passed
  got_failed="$(jq -r '[(.results.failed_checks // [])[].resource] | sort | join(" ")' "$out")"
  got_passed="$(jq -r '(.results.passed_checks // []) | length' "$out")"

  if [[ "$code" == "$want_code" && "$got_failed" == "$want_failed" && ("$want_code" != 0 || "$got_passed" -gt 0) ]]; then
    printf 'ok   %s\n' "$name"
    passed=$((passed + 1))
  else
    printf 'FAIL %s: exit %s (want %s), failed [%s] (want [%s]), passed %s\n' \
      "$name" "$code" "$want_code" "$got_failed" "$want_failed" "$got_passed"
    cat "$err" >&2
    failed=$((failed + 1))
  fi
}

expect "secrets in state are rejected" CKV_SERENO_1 1 \
  "aws_secretsmanager_secret_version.binary aws_secretsmanager_secret_version.string grafana_connections_metrics_endpoint_scrape_job.temporal grafana_contact_point.webhook random_password.db temporalcloud_apikey.worker tls_private_key.host" \
  -d "$fixtures/violation"
expect "write-only secret versions and credential-free contact points pass" CKV_SERENO_1 0 "" -d "$fixtures/clean"
expect "extra network rules are rejected" CKV_SERENO_2 1 \
  "aws_default_security_group.this aws_security_group.host aws_security_group_rule.legacy aws_vpc_security_group_egress_rule.host_ssh aws_vpc_security_group_ingress_rule.host_http" \
  -d "$fixtures/network-violation"
# The check matches on the module's path, so it scans infra/ as CI does.
expect "the network module passes" CKV_SERENO_2 0 "" \
  -d infra --skip-path infra/smoke --skip-path "$fixtures"

printf '%d passed, %d failed\n' "$passed" "$failed"
[[ "$failed" == 0 ]]

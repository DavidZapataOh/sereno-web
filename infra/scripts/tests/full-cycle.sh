#!/usr/bin/env bash
# Runs full-cycle.sh's inventory, the proof that a destroyed staging left nothing behind, against a fake
# `aws` that serves tagged resources per region, KMS key states and IAM users.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../full-cycle.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin" "$work/regions"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
[ "${FAKE_FAIL:-}" != "$1 $2" ] || { echo "An error occurred (ThrottlingException)" >&2; exit 254; }
region=""
args=("$@")
for i in "${!args[@]}"; do
  [ "${args[$i]}" = --region ] && region="${args[$((i + 1))]}"
done
case "$1 $2" in
  "resourcegroupstaggingapi get-resources")
    [[ " $* " == *" --tag-filters Key=env,Values=staging "* ]] || exit 1
    file="$FAKE_REGIONS/$region.json"
    if [ -f "$file" ]; then cat "$file"; else echo '{"ResourceTagMappingList": []}'; fi
    ;;
  "kms describe-key")
    key=""
    for i in "${!args[@]}"; do
      [ "${args[$i]}" = --key-id ] && key="${args[$((i + 1))]}"
    done
    state="$(jq -r --arg arn "$key" '.[$arn] // "Enabled"' "$FAKE_KMS")"
    printf '{"KeyMetadata": {"KeyState": "%s"}}\n' "$state"
    ;;
  "ec2 describe-"*)
    id=""
    for i in "${!args[@]}"; do
      [[ "${args[$i]}" != --*-ids ]] || id="${args[$((i + 1))]}"
    done
    if [[ " ${FAKE_GONE:-} " == *" $id "* ]]; then
      echo "An error occurred (InvalidResourceID.NotFound) when calling the operation: $id does not exist" >&2
      exit 254
    fi
    state=running
    [[ " ${FAKE_TERMINATED:-} " != *" $id "* ]] || state=terminated
    if [ "$2" = describe-instances ]; then
      printf '{"Reservations": [{"Instances": [{"InstanceId": "%s", "State": {"Name": "%s"}}]}]}\n' "$id" "$state"
    else
      echo '{"Items": [{}]}'
    fi
    ;;
  "rds describe-db-snapshots")
    if [ -n "${FAKE_SNAPSHOT_GONE:-}" ]; then
      echo "An error occurred (DBSnapshotNotFound) when calling the DescribeDBSnapshots operation" >&2
      exit 254
    fi
    echo '{"DBSnapshots": [{"Status": "available"}]}'
    ;;
  "iam list-users") if [ -n "${FAKE_USERS:-}" ]; then echo "$FAKE_USERS"; else echo '{"Users": []}'; fi ;;
  "iam list-access-keys") if [ -n "${FAKE_KEYS:-}" ]; then echo "$FAKE_KEYS"; else echo '{"AccessKeyMetadata": []}'; fi ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log"
export FAKE_REGIONS="$work/regions"
export FAKE_KMS="$work/kms.json"
# The inventory runs with the ambient credentials (CI's role, or in-account.sh's): no profile.
unset AWS_PROFILE

passed=0
failed=0

report() {
  if [ "$1" = ok ]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: $2"
  fi
}

reset() {
  rm -f "$FAKE_REGIONS"/*.json
  echo '{}' >"$FAKE_KMS"
  : >"$FAKE_AWS_LOG"
  unset FAKE_USERS FAKE_KEYS FAKE_FAIL FAKE_GONE FAKE_TERMINATED FAKE_SNAPSHOT_GONE
}

# resources <region> <arn=component|-> ...: the region's resources tagged env=staging; "-" leaves out the component tag.
resources() {
  local region="$1"
  shift
  jq -n --args '{ResourceTagMappingList: [$ARGS.positional[] | split("=") as [$arn, $component]
      | {ResourceARN: $arn, Tags: ([{Key: "env", Value: "staging"}, {Key: "project", Value: "sereno"}]
          + (if $component == "-" then [] else [{Key: "component", Value: $component}] end))}]}' \
    "$@" >"$FAKE_REGIONS/$region.json"
}

# What stays between sessions: bootstrap's buckets, OIDC provider and secret, and the latency targets.
baseline() {
  resources us-east-1 \
    "arn:aws:s3:::sereno-artifacts-333333333333=bootstrap" \
    "arn:aws:s3:::sereno-tfstate-333333333333=bootstrap" \
    "arn:aws:secretsmanager:us-east-1:333333333333:secret:sereno/staging/temporal/rotator-api-key-AbCdEf=bootstrap" \
    "arn:aws:iam::333333333333:oidc-provider/token.actions.githubusercontent.com=github-oidc" \
    "arn:aws:ec2:us-east-1:333333333333:instance/i-0a5b90a79031e6f05=smoke" \
    "$@"
}

run() {
  out="$(bash "$script" "$@" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ]; then
    report ok
  else
    report no "$2: expected exit $1, got exit $status ([$out] [$(cat "$work/stderr")])"
  fi
}

# expect_line <pattern> <description>: stdout has a line matching the extended regular expression.
expect_line() {
  if grep -Eq "$1" <<<"$out"; then report ok; else report no "$2: no line matching [$1] in [$out]"; fi
}

reset
baseline
run inventory
expect 0 "only what outlives the sessions"
expect_line '^inventory: empty' "the empty inventory says so"

reset
run inventory
expect 0 "an account without anything tagged"
if grep -q -- '--region us-east-1' "$FAKE_AWS_LOG" && grep -q -- '--region us-east-2' "$FAKE_AWS_LOG"; then
  report ok
else
  report no "the inventory covers us-east-1 and the recovery region us-east-2: $(cat "$FAKE_AWS_LOG")"
fi

reset
baseline "arn:aws:rds:us-east-1:333333333333:db:sereno-staging=database"
run inventory
expect 1 "a database left behind"
expect_line 'arn:aws:rds:us-east-1:333333333333:db:sereno-staging' "the leftover is listed"

reset
baseline "arn:aws:ec2:us-east-1:333333333333:vpc/vpc-0123456789abcdef0=-"
run inventory
expect 1 "a resource without a component tag is not ignored"

reset
resources us-east-2 "arn:aws:kms:us-east-2:333333333333:key/22222222-2222-2222-2222-222222222222=kms"
run inventory
expect 1 "a leftover in the recovery region"

# Deleting a KMS key only schedules it (7 days in staging), and a scheduled key costs nothing.
reset
baseline "arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111=kms"
echo '{"arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111": "PendingDeletion"}' >"$FAKE_KMS"
run inventory
expect 0 "a key pending deletion is tolerated"
expect_line '^pending deletion: arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111$' "and listed apart"

reset
baseline "arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111=kms"
run inventory
expect 1 "an enabled key is a leftover"
expect_line '^left: arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111' "the enabled key is listed as left"

reset
baseline
FAKE_USERS='{"Users": [{"UserName": "ci"}]}' FAKE_KEYS='{"AccessKeyMetadata": [{"UserName": "ci", "AccessKeyId": "AKIAEXAMPLE", "Status": "Active"}]}' run inventory
expect 1 "an IAM user with an access key in a member account"
expect_line 'ci' "the user is named"

reset
baseline
FAKE_USERS='{"Users": [{"UserName": "auditor"}]}' run inventory
expect 0 "a user without access keys"

# The tagging index keeps deleted EC2 resources for up to an hour; each resource's own describe call decides.
reset
baseline "arn:aws:ec2:us-east-1:333333333333:subnet/subnet-0c4f01e262467af0e=network" \
  "arn:aws:ec2:us-east-1:333333333333:security-group-rule/sgr-099974b69df891ce9=network" \
  "arn:aws:ec2:us-east-1:333333333333:instance/i-043f0b69452324297=host"
FAKE_GONE="subnet-0c4f01e262467af0e sgr-099974b69df891ce9" FAKE_TERMINATED=i-043f0b69452324297 run inventory
expect 0 "deleted EC2 resources still in the tagging index"
expect_line '^deleted: arn:aws:ec2:us-east-1:333333333333:subnet/subnet-0c4f01e262467af0e' "a deleted subnet is listed apart"
expect_line '^deleted: arn:aws:ec2:us-east-1:333333333333:instance/i-043f0b69452324297' "a terminated instance is listed apart"
if grep -q 'ec2 describe-security-group-rules --region us-east-1 --security-group-rule-ids sgr-099974b69df891ce9' "$FAKE_AWS_LOG"; then
  report ok
else
  report no "the rule is looked up by its own describe call: $(cat "$FAKE_AWS_LOG")"
fi

reset
baseline "arn:aws:ec2:us-east-1:333333333333:subnet/subnet-0c4f01e262467af0e=network" \
  "arn:aws:ec2:us-east-1:333333333333:instance/i-043f0b69452324297=host"
run inventory
expect 1 "EC2 resources that still exist"
expect_line '^left: arn:aws:ec2:us-east-1:333333333333:instance/i-043f0b69452324297' "a running instance is left"

for call in "ec2 describe-subnets" "resourcegroupstaggingapi get-resources" "kms describe-key" "iam list-users" "iam list-access-keys"; do
  reset
  baseline "arn:aws:kms:us-east-1:333333333333:key/11111111-1111-1111-1111-111111111111=kms" \
    "arn:aws:ec2:us-east-1:333333333333:subnet/subnet-0c4f01e262467af0e=network"
  FAKE_USERS='{"Users": [{"UserName": "auditor"}]}' FAKE_FAIL="$call" run inventory
  expect 2 "a failed $call is a read error, not an inventory"
done

reset
run inventory extra
expect 2 "inventory takes no arguments"

reset
run --hours 9
expect 2 "hours past 8"

reset
run frobnicate
expect 2 "an unknown command"

# The full cycle runs only locally with the founder's profile or with credentials already in staging.
reset
AWS_PROFILE=default run
expect 2 "a profile other than sereno"

# RDS deletes a destroyed instance's automated snapshots after the tagging index last saw them.
reset
baseline "arn:aws:rds:us-east-1:333333333333:snapshot:rds:sereno-staging-2026-11-18-06-03=database"
FAKE_SNAPSHOT_GONE=1 run inventory
expect 0 "a deleted automated snapshot still in the tagging index"
expect_line '^deleted: arn:aws:rds:us-east-1:333333333333:snapshot:rds:sereno-staging-2026-11-18-06-03' "it is listed apart"

reset
baseline "arn:aws:rds:us-east-1:333333333333:snapshot:rds:sereno-staging-2026-11-18-06-03=database"
run inventory
expect 1 "a snapshot that still exists is left"

echo "$passed passed"
[ "$failed" -eq 0 ]

#!/usr/bin/env bats
# region-drill.sh against fakes of aws, terraform, curl, dig and timeout. Every call goes to $CALLS with the
# region it reaches ("aws <region> ..."), so the tests can see what the drill touched after the region was lost.

bats_require_minimum_version 1.5.0

setup() {
  script="$BATS_TEST_DIRNAME/../region-drill.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  out="$BATS_TEST_TMPDIR/out"
  export CALLS="$BATS_TEST_TMPDIR/calls" STORE="$BATS_TEST_TMPDIR/store" PATH="$fakes:$PATH"
  mkdir -p "$fakes" "$STORE"
  : >"$CALLS"
  unset AWS_PROFILE
  export AWS_ACCOUNT_ID_STAGING=111111111111 CLOUDFLARE_API_TOKEN=test-token TF_VAR_cloudflare_zone_id=0123456789abcdef
  export REGION_DRILL_POLL_SECONDS=0 SSM_POLL_SECONDS=0
  export VERSION=0123456789abcdef0123456789abcdef01234567 FIXTURES="$BATS_TEST_DIRNAME/fixtures"

  cat >"$fakes/aws" <<'FAKE'
#!/usr/bin/env bash
region="${AWS_REGION:-none}"
args=()
while [ $# -gt 0 ]; do
  if [ "$1" = --region ]; then region="$2" && shift 2; else args+=("$1") && shift; fi
done
set -- "${args[@]}"
printf 'aws %s %s\n' "$region" "$*" >>"$CALLS"
arg() { local i; for i in "${!args[@]}"; do [ "${args[$i]}" = "$1" ] && { echo "${args[$((i + 1))]}"; return; }; done; }
case "$1 $2" in
  "sts get-caller-identity") echo 111111111111 ;;
  "organizations list-accounts") echo '{"Accounts": [{"Name": "sereno-staging", "Id": "111111111111"}]}' ;;
  "s3api get-object")
    if [ "$(arg --key)" = staging.tfstate ]; then
      echo '{"resources": [{"mode": "managed", "type": "aws_instance", "instances": [{"attributes": {"id": "i-0aaaaaaaaaaaaaaaa"}}]}]}' >"${args[-1]}"
      echo '{"ETag": "\"1\""}'
    else
      echo "An error occurred (NoSuchKey) when calling the GetObject operation" >&2
      exit 254
    fi ;;
  "ec2 describe-tags") echo '{"Tags": [{"Value": "2099-01-01T00:00:00Z"}]}' ;;
  "backup describe-backup-vault") echo "arn:aws:backup:us-east-2:111111111111:backup-vault:sereno-staging-recovery" ;;
  "ssm get-parameter")
    case "$(arg --name)" in
      */storage/documents_bucket) echo sereno-staging-documents-111111111111 ;;
      */database/instance_arn) echo arn:aws:rds:us-east-1:111111111111:db:sereno-staging ;;
      */keystore/table_arn) echo arn:aws:dynamodb:us-east-1:111111111111:table/sereno-keystore ;;
      */release-signing/public-key) printf -- '-----BEGIN PUBLIC KEY-----\nMFkw\n-----END PUBLIC KEY-----\n' ;;
      */temporal/namespace) echo sereno-staging.a1b2c ;;
      */temporal/address) echo us-east-1.aws.api.temporal.io:7233 ;;
      */telemetry/sentry_dsn/*) echo https://public@o1.ingest.sentry.io/1 ;;
      *) exit 254 ;;
    esac ;;
  "s3 cp")
    if [ "$3" = - ]; then cat >"$STORE/probe"
    elif [[ "$3" == *.sha256 ]]; then echo "$(printf 'a%.0s' {1..64})  api"
    else cat "$STORE/probe"
    fi ;;
  "s3api head-object") [ -z "${FAKE_MISSING:-}" ] || [[ "$*" != *"$FAKE_MISSING"* ]] ;;
  "s3api put-object") basename "$(arg --key)" >"$STORE/destroyed" ;;
  "s3api list-objects-v2")
    if [ "$(arg --prefix)" = destroyed-keys/ ]; then
      printf '{"Contents": [{"Key": "destroyed-keys/%s"}]}\n' "$(cat "$STORE/destroyed")"
      exit
    fi
    printf '{"Contents": [{"Key": "releases/api/%s/api", "LastModified": "2026-11-20T09:00:00Z"}]}\n' "$VERSION" ;;
  "dynamodb put-item") ;;
  "dynamodb get-item")
    if [[ "$*" == *drill-* ]]; then grep -o 'drill-[0-9TZ]*' <<<"$*" | head -n 1
    elif [ -f "$STORE/deleted" ]; then echo None
    else cat "$STORE/destroyed"
    fi ;;
  "dynamodb scan") printf '{"Items": [{"branch-key-id": {"S": "%s"}, "type": {"S": "branch:ACTIVE"}}]}\n' "$(cat "$STORE/destroyed")" ;;
  "dynamodb delete-item") [ -n "${FAKE_KEY_STAYS:-}" ] || : >"$STORE/deleted" ;;
  "backup start-backup-job") if [[ "$(arg --resource-arn)" == *:db:* ]]; then echo db-backup; else echo keystore-backup; fi ;;
  "backup describe-backup-job")
    if [ "$(arg --backup-job-id)" = db-backup ]; then point=arn:aws:rds:us-east-1:111111111111:snapshot:awsbackup:job-db
    else point=arn:aws:dynamodb:us-east-1:111111111111:table/sereno-keystore/backup/01; fi
    printf '{"State": "COMPLETED", "RecoveryPointArn": "%s", "CreationDate": "2026-11-20T04:55:00.000000-05:00"}\n' "$point" ;;
  "backup start-copy-job") if [[ "$(arg --recovery-point-arn)" == *:rds:* ]]; then echo db-copy; else echo keystore-copy; fi ;;
  "backup describe-copy-job")
    if [ "$(arg --copy-job-id)" = db-copy ]; then point=arn:aws:rds:us-east-2:111111111111:snapshot:awsbackup:copyjob-0a1b2c3d
    else point=arn:aws:backup:us-east-2:111111111111:recovery-point:0a1b2c3d; fi
    printf '{"CopyJob": {"State": "COMPLETED", "DestinationRecoveryPointArn": "%s"}}\n' "$point" ;;
  "kms describe-key") echo arn:aws:kms:us-east-2:111111111111:key/mrk-ks ;;
  "backup start-restore-job") echo keystore-restore ;;
  "backup describe-restore-job")
    echo x >>"$STORE/restore-polls"
    status=COMPLETED
    [ "$(wc -l <"$STORE/restore-polls")" -gt "${FAKE_RESTORE_RUNNING_POLLS:-0}" ] || status=RUNNING
    printf '{"Status": "%s", "CreatedResourceArn": "arn:aws:dynamodb:us-east-2:111111111111:table/sereno-keystore"}\n' "$status" ;;
  "ec2 create-tags") ;;
  "ec2 describe-instances") echo running ;;
  "ssm describe-instance-information") echo Online ;;
  "ssm send-command") params="$(arg --parameters)" && cat "${params#file://}" >>"$CALLS" && echo cmd-1 ;;
  "ssm get-command-invocation") echo '{"Status": "Success", "StandardOutputContent": "", "StandardErrorContent": ""}' ;;
  "dynamodb describe-table") exit 254 ;;
  "rds describe-db-instances") [ -n "${FAKE_DB_LEFT:-}" ] && [ ! -f "$STORE/db-deleted" ] && echo available || exit 254 ;;
  "rds delete-db-instance") : >"$STORE/db-deleted" ;;
  "rds wait") ;;
  *) echo "unexpected: aws $*" >&2; exit 1 ;;
esac
FAKE

  cat >"$fakes/terraform" <<'FAKE'
#!/usr/bin/env bash
[[ "$1" == -chdir=* ]] && shift
printf 'terraform %s\n' "$*" >>"$CALLS"
for arg in "$@"; do
  [[ "$arg" != -backend-config=* ]] || sed 's/^/backend: /' "${arg#-backend-config=}" >>"$CALLS"
done
case "$1 ${2:-} ${3:-}" in
  "output -raw host_instance_id") echo i-0123456789abcdef0 ;;
  "output -raw host_public_ip") echo 203.0.113.20 ;;
  "state list "*) cat "${FAKE_STATE:-$FIXTURES/state-recovery.txt}" ;;
  "show -json "*)
    if [ -n "${FAKE_PLAN:-}" ]; then cat "$FAKE_PLAN"
    elif [ -f "$STORE/destroy-plan" ]; then cat "$FIXTURES/plan-destroy.json"
    else cat "$FIXTURES/plan-create.json"
    fi ;;
  "plan "*) [[ " $* " != *" -destroy "* ]] || : >"$STORE/destroy-plan" ;;
esac
exit 0
FAKE

  cat >"$fakes/curl" <<'FAKE'
#!/usr/bin/env bash
printf 'curl %s\n' "$*" >>"$CALLS"
if [[ " $* " == *" -X DELETE "* ]]; then echo '{"success": true}'
elif [[ "$*" == *dns_records* ]]; then echo '{"result": [{"id": "r1", "name": "api.staging.sereno.finance", "content": "198.51.100.7"}]}'
elif [[ "$*" == */readyz* ]]; then printf 200
fi
FAKE

  cat >"$fakes/dig" <<'FAKE'
#!/usr/bin/env bash
echo 203.0.113.20
FAKE

  # GNU timeout as CI has it: logs its bound and runs the command.
  cat >"$fakes/timeout" <<'FAKE'
#!/usr/bin/env bash
printf 'timeout %s\n' "$*" >>"$CALLS"
while [[ "$1" == -* ]]; do shift 2; done
shift
exec "$@"
FAKE
  chmod +x "$fakes"/*
}

# drill: runs the drill with its log in $CALLS too, so its "region lost at" line splits the calls in order.
drill() { "$script" run "$out" 2>>"$CALLS"; }
after_loss() { sed -n '/ region lost at /,$p' "$CALLS"; }
before_loss() { sed '/ region lost at /,$d' "$CALLS"; }

@test "after the region is lost the drill touches only us-east-2 and Cloudflare" {
  run drill
  [ "$status" -eq 0 ]
  [ -n "$(after_loss)" ]
  run grep -E '^aws (us-east-1|none) ' <(after_loss)
  [ "$status" -eq 1 ]
  grep -q '^aws us-east-2 backup start-restore-job' <(after_loss)
}

@test "a key listed as destroyed goes again before the recovery stack is applied" {
  run drill
  [ "$status" -eq 0 ]
  jq -e '.checks.destroyed_key_gone' "$out/timeline.json"
  [ "$(grep -nE 'dynamodb delete-item|^terraform apply' "$CALLS" | head -n 1 | grep -c 'aws us-east-2 dynamodb delete-item')" -eq 1 ]
}

@test "a destroyed key that comes back fails the drill" {
  export FAKE_KEY_STAYS=1
  run drill
  [ "$status" -eq 1 ]
  grep -q "a destroyed key came back" "$CALLS"
}

@test "it reads every us-east-1 value it needs before the region is lost" {
  run drill
  [ "$status" -eq 0 ]
  for name in release-signing/public-key temporal/namespace temporal/address telemetry/sentry_dsn/api telemetry/sentry_dsn/worker; do
    grep -q "^aws us-east-1 ssm get-parameter --name /sereno/staging/$name " <(before_loss)
  done
  grep -q '^aws us-east-1 s3api list-objects-v2 --bucket sereno-artifacts-111111111111 ' <(before_loss)
  jq -e '.release_signing_public_key | startswith("-----BEGIN PUBLIC KEY-----")' "$out/recovery.tfvars.json"
  jq -e '.temporal.namespace == "sereno-staging.a1b2c" and .sentry_dsns.worker != ""' "$out/recovery.tfvars.json"
}

@test "the release it deploys is in the artifacts replica before the region is lost" {
  run drill
  [ "$status" -eq 0 ]
  for file in api api.release api.sigstore.json; do
    grep -q "^aws us-east-2 s3api head-object --bucket sereno-artifacts-recovery-111111111111 --key releases/api/$VERSION/$file" <(before_loss)
  done
  grep -q "sereno-deploy api $VERSION " "$CALLS"
}

@test "a release missing from the replica stops the drill before the region is lost" {
  export FAKE_MISSING="releases/api/$VERSION/api.sigstore.json" REGION_DRILL_REPLICATION_SECONDS=1
  run drill
  [ "$status" -eq 1 ]
  grep -q "did not reach the replicas" "$CALLS"
  run grep -c ' region lost at ' "$CALLS"
  [ "$output" -eq 0 ]
}

@test "the recovery state lives in the recovery region" {
  run drill
  [ "$status" -eq 0 ]
  grep -qx 'backend: bucket = "sereno-tfstate-recovery-111111111111"' "$CALLS"
  grep -qx 'backend: region = "us-east-2"' "$CALLS"
  run grep -E '^backend: (bucket = "sereno-tfstate-111111111111"|region = "us-east-1")' "$CALLS"
  [ "$status" -eq 1 ]
}

@test "teardown destroys with the state in the recovery region" {
  export FAKE_STATE=/dev/null
  run --separate-stderr "$script" teardown "$out"
  [ "$status" -eq 0 ]
  grep -qx 'backend: bucket = "sereno-tfstate-recovery-111111111111"' "$CALLS"
  grep -qx 'backend: region = "us-east-2"' "$CALLS"
}

@test "the serving deadline counts from the moment the region is lost" {
  # The steps after the loss take a few seconds, which must not move the deadline.
  export REGION_DRILL_POLL_SECONDS=1 FAKE_RESTORE_RUNNING_POLLS=3 REGION_DRILL_BUDGET_SECONDS=14000
  run --separate-stderr "$script" run "$out"
  [ "$status" -eq 0 ]
  jq -e '(.serving_deadline_at | fromdateiso8601) - (.region_lost_at | fromdateiso8601) - 14000 | fabs <= 1' "$out/timeline.json"
  jq -e '.budget_seconds == 14000 and .passed' "$out/report.json"
}

@test "a recovery that runs out of budget stops at the deadline" {
  export REGION_DRILL_BUDGET_SECONDS=2 REGION_DRILL_POLL_SECONDS=1 FAKE_RESTORE_RUNNING_POLLS=15
  start=$SECONDS
  run --separate-stderr "$script" run "$out"
  [ "$status" -eq 1 ]
  [ $((SECONDS - start)) -lt 10 ]
  [[ "$stderr" == *"the key store restore failed"* ]]
  run grep -c '^terraform apply' "$CALLS"
  [ "$output" -eq 0 ]
}

@test "terraform apply is bounded by what remains of the budget" {
  run --separate-stderr "$script" run "$out"
  [ "$status" -eq 0 ]
  line="$(grep '^timeout ' "$CALLS" | grep ' apply ')"
  read -r _ _ signal _ _ limit _ <<<"$line"
  [ "$signal" = INT ]
  [ "$limit" -gt 0 ] && [ "$limit" -le 14400 ]
}

@test "teardown deletes a restored database a failed run left outside the state" {
  export FAKE_DB_LEFT=1 FAKE_STATE=/dev/null
  run --separate-stderr "$script" teardown "$out"
  [ "$status" -eq 0 ]
  grep -q '^aws us-east-2 rds delete-db-instance --db-instance-identifier sereno-staging-recovery --skip-final-snapshot --delete-automated-backups' "$CALLS"
}

# The operator's path: AWS_PROFILE=sereno, every call through in-account.sh, whose own STS call takes its region
# from AWS_REGION. A copy of the scripts with a fake in-account.sh that logs the region it is handed.
@test "locally, in-account.sh reaches only us-east-2 after the region is lost" {
  tree="$BATS_TEST_TMPDIR/tree"
  mkdir -p "$tree/scripts/recovery" "$tree/infra/scripts" "$tree/infra/envs/recovery"
  cp -R "$BATS_TEST_DIRNAME/../"{region-drill.sh,destroy-listed-keys.sh,jq} "$tree/scripts/recovery/"
  for name in staging-status staging-ledger latest-release ssm-run; do
    cp "$BATS_TEST_DIRNAME/../../../infra/scripts/$name.sh" "$tree/infra/scripts/"
  done
  cat >"$tree/infra/scripts/in-account.sh" <<'FAKE'
#!/usr/bin/env bash
printf 'in-account %s %s\n' "${AWS_REGION:-none}" "$1" >>"$CALLS"
shift 2
exec "$@"
FAKE
  chmod +x "$tree/infra/scripts/in-account.sh"
  export HOME="$BATS_TEST_TMPDIR/home" AWS_PROFILE=sereno
  mkdir -p "$HOME/.config/sereno"
  echo test-token >"$HOME/.config/sereno/cloudflare-api-token"
  echo 0123456789abcdef >"$HOME/.config/sereno/cloudflare-zone-id"
  unset AWS_ACCOUNT_ID_STAGING CLOUDFLARE_API_TOKEN TF_VAR_cloudflare_zone_id

  run bash -c '"$1" run "$2" 2>>"$CALLS"' _ "$tree/scripts/recovery/region-drill.sh" "$out"
  [ "$status" -eq 0 ]
  grep -q '^in-account us-east-2 staging' <(after_loss)
  run grep -E '^in-account (us-east-1|none) |^aws (us-east-1|none) |organizations' <(after_loss)
  [ "$status" -eq 1 ]
}

@test "the recovery root is applied from a saved plan the guard passed" {
  run drill
  [ "$status" -eq 0 ]
  plan="$(sed -n 's/^terraform plan .*-out=\([^ ]*\).*/\1/p' "$CALLS")"
  [ -n "$plan" ]
  grep -q "^terraform show -json $plan\$" "$CALLS"
  grep -qx "terraform apply -lock-timeout=5m -no-color $plan" "$CALLS"
  # The plan is made after the loss, with the drill's variables, and bounded like the apply.
  grep -q "^terraform plan .*-var-file=$out/recovery.tfvars.json" <(after_loss)
  grep '^timeout ' "$CALLS" | grep -q ' plan '
}

@test "a recovery plan that would delete or replace anything stops the drill before the apply" {
  export FAKE_PLAN="$FIXTURES/plan-replace.json"
  run drill
  [ "$status" -eq 1 ]
  grep -q 'module.database.aws_db_instance.this' "$CALLS"
  run grep -c '^terraform apply' "$CALLS"
  [ "$output" -eq 0 ]
}

@test "teardown applies a saved destroy plan of exactly the recovery state" {
  mkdir -p "$out" && echo '{}' >"$out/recovery.tfvars.json"
  run --separate-stderr "$script" teardown "$out"
  [ "$status" -eq 0 ]
  plan="$(sed -n '/^terraform plan .* -destroy /s/.*-out=\([^ ]*\).*/\1/p' "$CALLS" | head -n 1)"
  [ -n "$plan" ]
  grep -q "^terraform show -json $plan\$" "$CALLS"
  grep -qx "terraform apply -lock-timeout=30m -no-color $plan" "$CALLS"
  run grep -E '^terraform destroy' "$CALLS"
  [ "$status" -eq 1 ]
}

@test "teardown refuses a destroy plan that does not match the recovery state" {
  mkdir -p "$out" && echo '{}' >"$out/recovery.tfvars.json"
  export FAKE_STATE="$BATS_TEST_TMPDIR/state"
  { cat "$FIXTURES/state-recovery.txt"; echo 'module.host.aws_eip.this'; } >"$FAKE_STATE"
  run --separate-stderr "$script" teardown "$out"
  [ "$status" -eq 1 ]
  [[ "$stderr" == *"module.host.aws_eip.this is in the recovery state but the plan does not delete it"* ]]
  run grep -c '^terraform apply' "$CALLS"
  [ "$output" -eq 0 ]
}

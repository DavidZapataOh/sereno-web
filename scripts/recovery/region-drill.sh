#!/usr/bin/env bash
# The regional recovery drill, on a staging session brought up with replication (staging.yml with
# replicate, or TF_VAR_replicate=true): the environment comes back in the recovery region from what lives
# there, and the drill measures how long that takes.
#   region-drill.sh run <out-dir>
#     1. Reads in us-east-1 everything the recovery needs from there (the staging contract in SSM, the release
#        public key, the latest API release) and writes the recovery root's variables (<out-dir>/recovery.tfvars.json,
#        no secrets).
#     2. Writes synthetic data in us-east-1: a probe document, a probe item in the key store and a key of somebody
#        listed as destroyed (the API keeps writing the recovery marker on its own), and waits until the probe, the
#        list and the release reach their replicas in us-east-2.
#     3. Backs up the database and the key store on demand into sereno-staging and copies both points to
#        sereno-staging-recovery, as the daily rule does.
#     4. Marks the region lost (region_lost_at). From then on it touches only us-east-2 and Cloudflare (the
#        recovery root's state lives in sereno-tfstate-recovery-<account_id>, in us-east-2) and has until region_lost_at plus
#        the budget: removes the environment's DNS records, restores the key store copy into sereno-keystore,
#        destroys again the keys listed as destroyed (destroy-listed-keys.sh),
#        applies infra/envs/recovery with the database copy (from a saved plan that jq/plan-guard.jq passes:
#        creates, the key store's import and in-place updates only), deploys the release from the artifacts replica on
#        the new host and waits for https://api.staging.sereno.finance/readyz to answer 200 from it (serving_at).
#     5. Checks the probe document in the replica and the probe item in the restored key store, where the
#        listed key must be gone, and judges
#        the timeline with jq/region-rto.jq.
#     Writes <out-dir>/timeline.json and <out-dir>/report.json, and leaves the recovery stack up for teardown.
#     At worst it ends about 70 minutes plus the budget after it starts.
#   region-drill.sh teardown <out-dir>
#     Destroys the recovery stack with <out-dir>/recovery.tfvars.json, from a saved destroy plan that must delete
#     exactly the resources in the recovery state, and anything a failed run left in the
#     recovery region outside the state: the restored key store table and database. Staging goes down
#     afterwards on its own path (staging.yml down).
# Locally it runs with AWS_PROFILE=sereno, like infra/scripts/full-cycle.sh: the CLI reaches the staging
# account through in-account.sh, Terraform through assume_role, and the Cloudflare token goes from
# ~/.config/sereno into the one command that needs it. With no profile it uses ambient credentials of the
# staging account, AWS_ACCOUNT_ID_STAGING, CLOUDFLARE_API_TOKEN and TF_VAR_cloudflare_zone_id.
# Exits 0 when the step passes, 1 when it fails and 2 on bad arguments or a staging that cannot be drilled.
# REGION_DRILL_POLL_SECONDS sets the polling interval (default 20), REGION_DRILL_BUDGET_SECONDS the RTO budget
# (default 14400) and REGION_DRILL_REPLICATION_SECONDS how long the probe and the release may take to reach
# their replicas (default 900).
set -euo pipefail

usage() { echo "usage: $(basename "$0") run|teardown <out-dir>" >&2; exit 2; }

[ $# -eq 2 ] && [[ "$1" =~ ^(run|teardown)$ ]] || usage
command="$1" out="$2"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

case "${AWS_PROFILE:-}" in
  sereno) local_run=true ;;
  "") local_run=false ;;
  *) echo "AWS_PROFILE must be sereno, or unset with credentials of the staging account" >&2; exit 2 ;;
esac

root="$(cd "$(dirname "$0")/../.." && pwd)"
scripts="$root/infra/scripts"
recovery_root="$root/infra/envs/recovery"
config="$HOME/.config/sereno"
env_name=staging
primary=us-east-1
recovery=us-east-2
domain=api.staging.sereno.finance
hostnames=(api auth mcp otel)
poll="${REGION_DRILL_POLL_SECONDS:-20}"
budget="${REGION_DRILL_BUDGET_SECONDS:-14400}"
replication_wait="${REGION_DRILL_REPLICATION_SECONDS:-900}"
for value in "$poll" "$budget" "$replication_wait"; do
  [[ "$value" =~ ^[0-9]+$ ]] || usage
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

log() { printf '%s %s\n' "$(date -u +%H:%M:%SZ)" "$*" >&2; }
die() { log "error: $1"; exit "${2:-1}"; }
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }
# utc <ISO 8601 time with a Z or an offset>: the same instant as YYYY-MM-DDTHH:MM:SSZ.
utc() {
  jq -rn --arg t "$1" '$t | capture("^(?<s>[0-9-]{10}T[0-9:]{8})(\\.[0-9]+)?(?<z>Z|(?<sign>[+-])(?<h>[0-9]{2}):(?<m>[0-9]{2}))$")
    | (.s + "Z" | fromdateiso8601) - (if .z == "Z" then 0 else (if .sign == "+" then 1 else -1 end) * ((.h | tonumber) * 3600 + (.m | tonumber) * 60) end)
    | todate'
}

as_staging() {
  if [ "$local_run" = true ]; then
    "$scripts/in-account.sh" staging -- "$@"
  else
    "$@"
  fi
}
# AWS_REGION too: locally in-account.sh's own STS call takes its region from it.
aws1() { AWS_REGION="$primary" as_staging aws --region "$primary" "$@"; }
aws2() { AWS_REGION="$recovery" as_staging aws --region "$recovery" "$@"; }

if [ "$local_run" = true ]; then
  account_id="$(aws organizations list-accounts --output json |
    jq -r '.Accounts[] | select(.Name == "sereno-staging") | .Id')"
  [ -s "$config/cloudflare-api-token" ] && [ -s "$config/cloudflare-zone-id" ] || die "missing the Cloudflare token or zone id in $config" 2
  export TF_VAR_assume_role_arn="arn:aws:iam::$account_id:role/OrganizationAccountAccessRole"
  export TF_VAR_cloudflare_zone_id="${TF_VAR_cloudflare_zone_id:-$(<"$config/cloudflare-zone-id")}"
else
  account_id="${AWS_ACCOUNT_ID_STAGING:-}"
  for name in CLOUDFLARE_API_TOKEN TF_VAR_cloudflare_zone_id; do
    [ -n "${!name:-}" ] || die "$name is not set" 2
  done
fi
[[ "$account_id" =~ ^[0-9]{12}$ ]] || die "no staging account id" 2
caller="$(aws1 sts get-caller-identity --query Account --output text)"
[ "$caller" = "$account_id" ] || die "the credentials reach account $caller, not the staging account $account_id" 2
export TF_IN_AUTOMATION=true TF_INPUT=false AWS_REGION="$primary"
state_bucket="sereno-tfstate-$account_id"
recovery_state_bucket="sereno-tfstate-recovery-$account_id"

# The token travels in a header file, never in argv.
(
  umask 077
  if [ "$local_run" = true ]; then
    printf 'Authorization: Bearer %s\n' "$(<"$config/cloudflare-api-token")"
  else
    printf 'Authorization: Bearer %s\n' "$CLOUDFLARE_API_TOKEN"
  fi >"$work/cloudflare.header"
)

# tf <args...>: Terraform in the recovery root. With tf_limit set, GNU timeout (where there is one, as in CI)
# interrupts it once those seconds run out; SIGINT lets Terraform stop and save its state.
tf() {
  local bound=()
  if [ -n "${tf_limit:-}" ] && command -v timeout >/dev/null; then
    bound=(timeout -s INT -k 300 "$tf_limit")
  fi
  (
    if [ "$local_run" = true ]; then
      CLOUDFLARE_API_TOKEN="$(<"$config/cloudflare-api-token")"
      export CLOUDFLARE_API_TOKEN
    fi
    exec ${bound[@]+"${bound[@]}"} terraform -chdir="$recovery_root" "$@"
  )
}

tf_init() {
  {
    echo "bucket = \"$recovery_state_bucket\""
    echo "region = \"$recovery\""
    if [ "$local_run" = true ]; then
      printf 'assume_role = {\n  role_arn = "%s"\n}\n' "$TF_VAR_assume_role_arn"
    fi
  } >"$work/backend.tfbackend"
  tf init -reconfigure -backend-config="$work/backend.tfbackend" -no-color >/dev/null
}

# wait_job <what> <seconds> <command...>: runs the command every $poll seconds until it prints a final state,
# then prints what follows COMPLETED; fails on a failed state or at the deadline.
wait_job() {
  local what="$1" limit="$2" state deadline=$((SECONDS + $2))
  shift 2
  while :; do
    state="$("$@")"
    case "${state%% *}" in
      COMPLETED) echo "${state#* }"; return 0 ;;
      FAILED | ABORTED | EXPIRED | PARTIAL) log "$what ended $state"; return 1 ;;
    esac
    [ "$SECONDS" -lt "$deadline" ] || { log "$what still ${state%% *} after ${limit}s"; return 1; }
    sleep "$poll"
  done
}

# shellcheck disable=SC2329 # called through wait_job
backup_state() {
  aws1 backup describe-backup-job --backup-job-id "$1" --output json |
    jq -r '"\(.State) \(.RecoveryPointArn // "") \(.CreationDate // "")"'
}
# shellcheck disable=SC2329 # called through wait_job
copy_state() {
  aws1 backup describe-copy-job --copy-job-id "$1" --output json |
    jq -r '.CopyJob | "\(.State) \(.DestinationRecoveryPointArn // "")"'
}
# shellcheck disable=SC2329 # called through wait_job
restore_state() {
  aws2 backup describe-restore-job --restore-job-id "$1" --output json | jq -r '"\(.Status) \(.CreatedResourceArn // "")"'
}

contract() { aws1 ssm get-parameter --name "/sereno/$env_name/$1" --query Parameter.Value --output text; }

# backup_and_copy <resource-arn> <backup seconds> <copy seconds>: prints "<copy point arn> <source creation time>".
# A job that has not started within an hour expires (AWS Backup's shortest start window).
backup_and_copy() {
  local job copy point created copied
  job="$(aws1 backup start-backup-job --backup-vault-name "sereno-$env_name" --resource-arn "$1" \
    --iam-role-arn "$role_arn" --start-window-minutes 60 --lifecycle DeleteAfterDays=1 --query BackupJobId --output text)"
  log "backup job $job for $1"
  read -r point created < <(wait_job "backup $job" "$2" backup_state "$job") || return 1
  [ -n "$point" ] || return 1
  copy="$(aws1 backup start-copy-job --recovery-point-arn "$point" --source-backup-vault-name "sereno-$env_name" \
    --destination-backup-vault-arn "$recovery_vault_arn" --iam-role-arn "$role_arn" \
    --lifecycle DeleteAfterDays=1 --query CopyJobId --output text)"
  log "copy job $copy for $point"
  copied="$(wait_job "copy $copy" "$3" copy_state "$copy")" || return 1
  echo "$copied $(utc "$created")"
}

# The environment's A records, from Cloudflare.
records() {
  local name
  for name in "${hostnames[@]}"; do
    curl -fsS -H @"$work/cloudflare.header" \
      "https://api.cloudflare.com/client/v4/zones/$TF_VAR_cloudflare_zone_id/dns_records?type=A&name=$name.$env_name.sereno.finance" |
      jq -r '.result[] | "\(.id) \(.name) \(.content)"'
  done
}

# guarded_plan <apply|destroy> <plan args...>: saves a plan to $work/recovery.tfplan and fails unless
# jq/plan-guard.jq passes it; destroy checks it against the recovery state's resources.
guarded_plan() {
  local mode="$1" state=""
  shift
  tf plan -out="$work/recovery.tfplan" "$@" >"$out/plan-$mode.log" 2>&1 || { tail -40 "$out/plan-$mode.log" >&2; return 1; }
  tf show -json "$work/recovery.tfplan" >"$work/plan.json" || return 1
  [ "$mode" = apply ] || state="$(tf state list)" || return 1
  jq -c --arg mode "$mode" --arg state "$state" -f "$root/scripts/recovery/jq/plan-guard.jq" "$work/plan.json" >&2 ||
    { log "the recovery plan failed its guard ($mode); nothing was applied"; return 1; }
}

destroy_stack() {
  guarded_plan destroy -destroy -lock-timeout=30m -no-color -var-file="$out/recovery.tfvars.json" &&
    tf apply -lock-timeout=30m -no-color "$work/recovery.tfplan"
}

teardown() {
  local code=0 table db
  tf_init || return 1
  if [ -s "$out/recovery.tfvars.json" ]; then
    destroy_stack || destroy_stack || code=1
  elif [ -n "$(tf state list 2>/dev/null)" ]; then
    log "the recovery stack has resources but no variables in $out; destroy it by hand (infra/README.md)"
    code=1
  fi
  # A run that failed before the apply leaves the restored table outside the state, and an apply interrupted
  # at the deadline may leave the database it was restoring.
  if table="$(aws2 dynamodb describe-table --table-name sereno-keystore --query Table.TableStatus --output text 2>/dev/null)"; then
    log "deleting the restored key store table ($table)"
    aws2 dynamodb delete-table --table-name sereno-keystore >/dev/null || code=1
    aws2 dynamodb wait table-not-exists --table-name sereno-keystore || code=1
  fi
  if db="$(aws2 rds describe-db-instances --db-instance-identifier "sereno-$env_name-recovery" \
    --query 'DBInstances[0].DBInstanceStatus' --output text 2>/dev/null)"; then
    log "deleting the restored database left outside the state ($db)"
    aws2 rds delete-db-instance --db-instance-identifier "sereno-$env_name-recovery" --skip-final-snapshot \
      --delete-automated-backups >/dev/null || code=1
    aws2 rds wait db-instance-deleted --db-instance-identifier "sereno-$env_name-recovery" || code=1
  fi
  [ "$code" -eq 0 ] && log "the recovery region holds nothing of the drill"
  return "$code"
}

if [ "$command" = teardown ]; then
  teardown
  exit $?
fi

status="$(as_staging "$scripts/staging-status.sh" "$state_bucket")"
[[ "$status" == up* ]] || die "staging is $status; bring it up with replication first" 2
expires="${status#up }"
role_arn="arn:aws:iam::$account_id:role/sereno-$env_name-backup"
recovery_vault_arn="$(aws2 backup describe-backup-vault --backup-vault-name "sereno-$env_name-recovery" \
  --query BackupVaultArn --output text 2>/dev/null)" ||
  die "sereno-$env_name-recovery does not exist: staging was brought up without replication" 2
documents="$(contract storage/documents_bucket)"
replica="sereno-$env_name-documents-recovery-$account_id"
db_arn="$(contract database/instance_arn)"
table_arn="$(contract keystore/table_arn)"
artifacts="sereno-artifacts-$account_id"
artifacts_replica="sereno-artifacts-recovery-$account_id"
run_id="$(date -u +%Y%m%dT%H%M%SZ)"
probe_key="$env_name/drill/region-$run_id.txt"
destroyed="$(uuidgen | tr '[:upper:]' '[:lower:]')"

# Everything the recovery reads from us-east-1, read while it answers.
jq -n --arg key "$(contract release-signing/public-key)" \
  --arg namespace "$(contract temporal/namespace)" --arg address "$(contract temporal/address)" \
  --arg api "$(contract telemetry/sentry_dsn/api)" --arg worker "$(contract telemetry/sentry_dsn/worker)" \
  --arg env "$env_name" --arg region "$recovery" '{
    environment: $env, region: $region, release_signing_public_key: $key,
    temporal: {namespace: $namespace, address: $address}, sentry_dsns: {api: $api, worker: $worker}
  }' >"$work/variables.json"
read -r version sha256 < <(AWS_REGION="$primary" as_staging "$scripts/latest-release.sh" "$artifacts" api) ||
  die "no API release in $artifacts"
log "latest API release: $version"

log "writing the probe document and key store item ($run_id)"
printf 'region drill %s\n' "$run_id" | aws1 s3 cp - "s3://$documents/$probe_key" --only-show-errors
aws1 dynamodb put-item --table-name sereno-keystore \
  --item "{\"branch-key-id\":{\"S\":\"drill-$run_id\"},\"type\":{\"S\":\"drill\"}}"
aws1 dynamodb put-item --table-name sereno-keystore \
  --item "{\"branch-key-id\":{\"S\":\"$destroyed\"},\"type\":{\"S\":\"branch:ACTIVE\"}}"
aws1 s3api put-object --bucket "$documents" --key "destroyed-keys/$destroyed" >/dev/null

# replicated: the probe document, the list of destroyed keys and every file sereno-deploy installs are in their us-east-2 replicas.
replicated() {
  local file
  aws2 s3api head-object --bucket "$replica" --key "$probe_key" >/dev/null 2>&1 || return 1
  aws2 s3api head-object --bucket "$replica" --key "destroyed-keys/$destroyed" >/dev/null 2>&1 || return 1
  for file in api api.release api.sigstore.json; do
    aws2 s3api head-object --bucket "$artifacts_replica" --key "releases/api/$version/$file" >/dev/null 2>&1 || return 1
  done
}
deadline=$((SECONDS + replication_wait))
until replicated; do
  [ "$SECONDS" -lt "$deadline" ] || die "the probe document, the list of destroyed keys or release $version did not reach the replicas in ${replication_wait}s"
  sleep "$poll"
done
log "the probe document, the list of destroyed keys and release $version reached the replicas"

# Both resources at once: the database's backup and copy take longest.
backup_and_copy "$db_arn" 1500 1200 >"$work/db.copy" &
db_job=$!
backup_and_copy "$table_arn" 900 900 >"$work/table.copy" &
table_job=$!
wait "$db_job" || die "the database backup or its copy failed"
wait "$table_job" || die "the key store backup or its copy failed"
read -r db_point db_taken <"$work/db.copy"
read -r table_point _ <"$work/table.copy"
log "copies in $recovery: $db_point, $table_point"
jq --arg point "$db_point" '. + {recovery_point_arn: $point}' "$work/variables.json" >"$out/recovery.tfvars.json"
tf_init

# From here the primary region counts as lost: everything below uses only the recovery region and Cloudflare,
# and must be serving by region_lost_at + budget.
region_lost_at="$(now)"
deadline=$((SECONDS + budget))
log "region lost at $region_lost_at; serving by +${budget}s"
left() { echo $((deadline - SECONDS)); }

records >"$work/records"
while read -r id name content; do
  log "removing $name -> $content"
  curl -fsS -X DELETE -H @"$work/cloudflare.header" \
    "https://api.cloudflare.com/client/v4/zones/$TF_VAR_cloudflare_zone_id/dns_records/$id" >/dev/null
done <"$work/records"
dns_released_at="$(now)"

keystore_key="$(aws2 kms describe-key --key-id alias/sereno/keystore --query KeyMetadata.Arn --output text)"
restore="$(aws2 backup start-restore-job --recovery-point-arn "$table_point" --iam-role-arn "$role_arn" \
  --resource-type DynamoDB --metadata "$(jq -nc --arg key "$keystore_key" \
    '{targetTableName: "sereno-keystore", encryptionType: "KMS", kmsMasterKeyArn: $key}')" \
  --query RestoreJobId --output text)"
log "restore job $restore for the key store"
wait_job "restore $restore" "$(left)" restore_state "$restore" >/dev/null || die "the key store restore failed"
AWS_REGION="$recovery" as_staging "$root/scripts/recovery/destroy-listed-keys.sh" "$replica" sereno-keystore "$recovery" >&2 ||
  die "the keys listed as destroyed are still in the restored key store"
keystore_restored_at="$(now)"

[ "$(left)" -gt 0 ] || die "out of budget before the recovery apply"
tf_limit="$(left)" guarded_plan apply -lock-timeout=5m -no-color -var-file="$out/recovery.tfvars.json" ||
  die "the recovery plan failed"
[ "$(left)" -gt 0 ] || die "out of budget before the recovery apply"
tf_limit="$(left)" tf apply -lock-timeout=5m -no-color "$work/recovery.tfplan" >"$out/apply.log" 2>&1 ||
  { tail -40 "$out/apply.log" >&2; die "the recovery apply failed"; }
applied_at="$(now)"
host="$(tf output -raw host_instance_id)"
ip="$(tf output -raw host_public_ip)"
log "recovery host $host at $ip"
aws2 ec2 create-tags --resources "$host" --tags "Key=sereno:expires-at,Value=$expires"

# ssm-run waits up to its timeout for the agent and then as long again for the command, plus 2 minutes.
deploy_limit=$((($(left) - 120) / 2))
[ "$deploy_limit" -le 1800 ] || deploy_limit=1800
[ "$deploy_limit" -gt 0 ] || die "out of budget before the deploy"
AWS_REGION="$recovery" as_staging "$scripts/ssm-run.sh" "$host" "$deploy_limit" \
  "cloud-init status --wait >/dev/null || true; sereno-deploy api $version $sha256" >"$out/deploy.log" 2>&1 ||
  { tail -40 "$out/deploy.log" >&2; die "the API did not deploy on the recovery host"; }
deployed_at="$(now)"

serving_at=null
while [ "$(left)" -gt 0 ]; do
  if [ "$(dig +short @1.1.1.1 "$domain" A)" = "$ip" ] &&
    [ "$(curl -sS -o /dev/null -w '%{http_code}' --max-time 10 --resolve "$domain:443:$ip" "https://$domain/readyz" || true)" = 200 ]; then
    serving_at="\"$(now)\""
    break
  fi
  sleep "$poll"
done
log "serving at $serving_at"

document_replicated=false
aws2 s3 cp "s3://$replica/$probe_key" - 2>/dev/null | grep -qx "region drill $run_id" && document_replicated=true
keystore_restored=false
[ "$(aws2 dynamodb get-item --table-name sereno-keystore \
  --key "{\"branch-key-id\":{\"S\":\"drill-$run_id\"},\"type\":{\"S\":\"drill\"}}" \
  --query 'Item."branch-key-id".S' --output text 2>/dev/null)" = "drill-$run_id" ] && keystore_restored=true
destroyed_gone=false
[ "$(aws2 dynamodb get-item --table-name sereno-keystore \
  --key "{\"branch-key-id\":{\"S\":\"$destroyed\"},\"type\":{\"S\":\"branch:ACTIVE\"}}" \
  --query 'Item."branch-key-id".S' --output text)" = None ] && destroyed_gone=true

jq -n --arg env "$env_name" --arg point "$db_point" --arg taken "$db_taken" --arg table "$table_point" \
  --arg lost "$region_lost_at" --argjson left "$(left)" --arg dns "$dns_released_at" --arg keystore "$keystore_restored_at" \
  --arg applied "$applied_at" --arg deployed "$deployed_at" --argjson serving "$serving_at" \
  --arg version "$version" --arg ip "$ip" --argjson document "$document_replicated" --argjson item "$keystore_restored" \
  --argjson gone "$destroyed_gone" '{
    environment: $env, recovery_point_arn: $point, recovery_point_created_at: $taken,
    keystore_recovery_point_arn: $table, region_lost_at: $lost,
    serving_deadline_at: (now | floor + $left | todate), dns_released_at: $dns,
    keystore_restored_at: $keystore, applied_at: $applied, deployed_at: $deployed, serving_at: $serving,
    api_version: $version, recovery_ip: $ip,
    checks: {document_replicated: $document, keystore_item_restored: $item, destroyed_key_gone: $gone}
  }' >"$out/timeline.json"

code=0
jq --argjson budget_seconds "$budget" -f "$root/scripts/recovery/jq/region-rto.jq" "$out/timeline.json" >"$out/report.json" 2>&1 || code=1
jq -c . "$out/report.json"
[ "$document_replicated" = true ] || { log "the probe document is missing from the documents replica"; code=1; }
[ "$keystore_restored" = true ] || { log "the probe item is missing from the restored key store"; code=1; }
[ "$destroyed_gone" = true ] || { log "a destroyed key came back with the restored key store"; code=1; }
exit "$code"

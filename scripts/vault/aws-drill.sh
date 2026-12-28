#!/usr/bin/env bash
# Tries the encryption of people's data against KMS, DynamoDB and S3 themselves,
# in the staging account, and takes away all it made. A few cents each time.
# Usage: AWS_PROFILE=sereno scripts/vault/aws-drill.sh
#
# The temporary credentials live only in the environment of this process and of
# the test: never on disk, in output or in any argv.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
if [ "${1:-}" != --inside ]; then
  exec "$root/infra/scripts/in-account.sh" staging -- env DRILL_CALLER="${AWS_PROFILE:-}" "$0" --inside
fi

export AWS_REGION=us-east-1 AWS_PAGER=""
recovery=us-east-2
name="sereno-vault-drill-$(date +%s)"
account="$(aws sts get-caller-identity --query Account --output text)"
key="" replica="" table="" bucket=""

cleanup() {
  local status=$?
  set +e
  if [ -n "$bucket" ]; then
    aws s3api list-object-versions --bucket "$name" --output json |
      jq -c '{Objects: [(.Versions // [])[], (.DeleteMarkers // [])[] | {Key, VersionId}], Quiet: true} | select(.Objects | length > 0)' |
      while read -r all; do aws s3api delete-objects --bucket "$name" --delete "$all" >/dev/null; done
    aws s3api delete-bucket --bucket "$name" || status=1
  fi
  [ -z "$table" ] || aws dynamodb delete-table --table-name "$name" >/dev/null || status=1
  # A key cannot go at once: seven days is the least, and they are not charged.
  [ -z "$replica" ] || aws kms schedule-key-deletion --region "$recovery" --key-id "$replica" --pending-window-in-days 7 >/dev/null || status=1
  [ -z "$key" ] || aws kms schedule-key-deletion --key-id "$key" --pending-window-in-days 7 >/dev/null || status=1
  [ "$status" -eq 0 ] && echo "nothing left" || echo "FAILED, or something may be left: $name" >&2
  exit "$status"
}
trap cleanup EXIT

key="$(aws kms create-key --multi-region --description "$name" --tags TagKey=project,TagValue=sereno --query KeyMetadata.Arn --output text)"
key_id="${key##*/}"
replica="$(aws kms replicate-key --key-id "$key_id" --replica-region "$recovery" --description "$name" --query ReplicaKeyMetadata.Arn --output text)"
aws dynamodb create-table --table-name "$name" --billing-mode PAY_PER_REQUEST \
  --attribute-definitions AttributeName=branch-key-id,AttributeType=S AttributeName=type,AttributeType=S \
  --key-schema AttributeName=branch-key-id,KeyType=HASH AttributeName=type,KeyType=RANGE \
  --sse-specification "Enabled=true,SSEType=KMS,KMSMasterKeyId=$key" >/dev/null
table=made
aws s3api create-bucket --bucket "$name" >/dev/null
bucket=made
aws s3api put-bucket-versioning --bucket "$name" --versioning-configuration Status=Enabled
aws s3api put-bucket-encryption --bucket "$name" --server-side-encryption-configuration \
  "{\"Rules\":[{\"ApplyServerSideEncryptionByDefault\":{\"SSEAlgorithm\":\"aws:kms\",\"KMSMasterKeyID\":\"$key\"},\"BucketKeyEnabled\":true}]}"
aws dynamodb wait table-exists --table-name "$name"
until [ "$(aws kms describe-key --region "$recovery" --key-id "$key_id" --query KeyMetadata.KeyState --output text)" = Enabled ]; do sleep 2; done

# What infra/modules/host gives the server. Here one KMS key stands for two, so
# GenerateDataKey is allowed only through S3.
policy="$(jq -nc --arg key "$key" --arg replica "$replica" --arg bucket "arn:aws:s3:::$name" \
  --arg table "arn:aws:dynamodb:us-east-1:$account:table/$name" '{Version: "2012-10-17", Statement: [
    {Effect: "Allow", Action: "kms:Decrypt", Resource: [$key, $replica]},
    {Effect: "Allow", Action: "kms:GenerateDataKey", Resource: $key,
     Condition: {StringEquals: {"kms:ViaService": "s3.us-east-1.amazonaws.com"}}},
    {Effect: "Allow", Action: "dynamodb:GetItem", Resource: $table},
    {Effect: "Allow", Action: "s3:ListBucket", Resource: $bucket},
    {Effect: "Allow", Action: ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"], Resource: ($bucket + "/documents/*")}]}')"
{
  read -r SERVER_ACCESS_KEY_ID
  read -r SERVER_SECRET_ACCESS_KEY
  read -r SERVER_SESSION_TOKEN
} < <(env -u AWS_ACCESS_KEY_ID -u AWS_SECRET_ACCESS_KEY -u AWS_SESSION_TOKEN AWS_PROFILE="$DRILL_CALLER" \
  aws sts assume-role --role-arn "arn:aws:iam::$account:role/OrganizationAccountAccessRole" \
  --role-session-name vault-drill-server --policy "$policy" --duration-seconds 900 --output json |
  jq -r '.Credentials | .AccessKeyId, .SecretAccessKey, .SessionToken') || true
[ -n "${SERVER_SESSION_TOKEN:-}" ] || { echo "cannot sign in as the server" >&2; exit 1; }
export SERVER_ACCESS_KEY_ID SERVER_SECRET_ACCESS_KEY SERVER_SESSION_TOKEN
export ADMIN_ACCESS_KEY_ID="$AWS_ACCESS_KEY_ID" ADMIN_SECRET_ACCESS_KEY="$AWS_SECRET_ACCESS_KEY" ADMIN_SESSION_TOKEN="$AWS_SESSION_TOKEN"
export DRILL_TABLE="$name" DRILL_BUCKET="$name" DRILL_KEY_ARN="$key" DRILL_REPLICA_ARN="$replica"

cd "$root"
cargo nextest run --workspace --test keys --locked --run-ignored only --no-capture \
  -E 'test(a_key_lives_and_dies_in_aws)'

# As a copy from before the destruction would bring it back.
ana="$(aws s3api list-objects-v2 --bucket "$name" --prefix destroyed-keys/ --query 'Contents[0].Key' --output text)"
aws dynamodb put-item --table-name "$name" \
  --item "{\"branch-key-id\":{\"S\":\"${ana#destroyed-keys/}\"},\"type\":{\"S\":\"branch:ACTIVE\"}}"
[ "$(scripts/recovery/destroy-listed-keys.sh "$name" "$name" us-east-1 | tee /dev/stderr)" = "1 people listed, 1 rows destroyed" ]

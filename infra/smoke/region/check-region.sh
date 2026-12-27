#!/usr/bin/env bash
# Reports whether a region offers what the platform needs. Read-only AWS calls.
# Usage: check-region.sh <region> [--require <service>...]
#   --require replaces the default service list; names follow
#   /aws/service/global-infrastructure/regions/<region>/services.
# Prints JSON on stdout; exits 1 when any required service is missing.
set -euo pipefail

default_services=(kms rds ec2 secretsmanager s3 guardduty bedrock)

[ $# -ge 1 ] || { echo "usage: $(basename "$0") <region> [--require <service>...]" >&2; exit 2; }
region="$1"
shift
required=("${default_services[@]}")
if [ $# -gt 0 ]; then
  [ "$1" = --require ] && [ $# -ge 2 ] || { echo "usage: $(basename "$0") <region> [--require <service>...]" >&2; exit 2; }
  shift
  required=("$@")
fi

available="$(aws ssm get-parameters-by-path \
  --region us-east-1 \
  --path "/aws/service/global-infrastructure/regions/$region/services" \
  --query 'Parameters[].Name' --output json |
  jq 'map(split("/") | last)')"

pg18="$(aws rds describe-db-engine-versions --region "$region" \
  --engine postgres --engine-version 18 \
  --query 'DBEngineVersions[].EngineVersion' --output json)"

host_offered="$(aws ec2 describe-instance-type-offerings --region "$region" \
  --filters Name=instance-type,Values=t4g.small \
  --query 'length(InstanceTypeOfferings) > `0`' --output json)"

# Pinned to the newest 18.x so the answer is about PostgreSQL 18, not another major.
db_offered=false
newest_pg18="$(jq -r 'sort_by(split(".") | map(tonumber)) | last // empty' <<<"$pg18")"
if [ -n "$newest_pg18" ]; then
  db_offered="$(aws rds describe-orderable-db-instance-options --region "$region" \
    --engine postgres --engine-version "$newest_pg18" --db-instance-class db.t4g.micro \
    --query 'length(OrderableDBInstanceOptions) > `0`' --output json)"
fi

# Bedrock errors where the service is absent; that means no models, not a failed check.
models="$(aws bedrock list-foundation-models --region "$region" --by-provider anthropic \
  --query 'modelSummaries[].modelId' --output json 2>/dev/null || echo '[]')"

local_zones="$(aws ec2 describe-availability-zones --region "$region" --all-availability-zones \
  --filters Name=zone-type,Values=local-zone \
  --query 'AvailabilityZones[].ZoneName' --output json)"

result="$(jq -n \
  --arg region "$region" \
  --argjson available "$available" \
  --argjson required "$(jq -cn '$ARGS.positional' --args "${required[@]}")" \
  --argjson pg18 "$pg18" \
  --argjson host_offered "$host_offered" \
  --argjson db_offered "$db_offered" \
  --argjson models "$models" \
  --argjson local_zones "$local_zones" '
  ($required | map({key: ., value: (. as $s | $available | index($s) != null)}) | from_entries) as $services
  | {
      region: $region,
      services: $services,
      rds_postgresql_18: $pg18,
      host_instance_offered: $host_offered,
      db_instance_offered: $db_offered,
      bedrock_anthropic_models: $models,
      local_zones: $local_zones,
      missing: [$services | to_entries[] | select(.value | not) | .key]
    }')"

printf '%s\n' "$result"
jq -e '.missing == []' <<<"$result" >/dev/null

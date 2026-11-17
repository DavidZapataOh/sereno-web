#!/usr/bin/env bash
# Proves the staging account holds nothing from the smoke checks beyond the named components.
# Usage: AWS_PROFILE=sereno assert-empty.sh [network] [artifacts] [latency]
#   network    VPC, subnets, internet gateway, route tables, security groups and VPC endpoints in us-east-1
#   artifacts  the smoke-artifacts-<account> bucket
#   latency    VPC pieces, security group rules, instances, their volumes and Elastic IPs whose Name starts with
#              smoke-latency, in either region
# KMS keys pending deletion are always tolerated: AWS keeps them for at least 7 days.
# Exits 1 and prints every resource outside those components.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
regions=(us-east-1 sa-east-1)

if [ "${1:-}" != --in-staging ]; then
  for component in "$@"; do
    case "$component" in
      network | artifacts | latency) ;;
      *)
        echo "unknown component: $component (expected network, artifacts or latency)" >&2
        exit 2
        ;;
    esac
  done
  exec bash "$here/../../scripts/in-account.sh" staging -- bash "$here/assert-empty.sh" --in-staging "$@"
fi
shift

expected="$(jq -cn '$ARGS.positional' --args "$@")"

name_of='(.Tags // []) | map(select(.Key == "Name") | .Value) | first // ""'

key_state() {
  aws kms describe-key --region "$1" --key-id "$2" --query KeyMetadata.KeyState --output text 2>/dev/null || echo Unknown
}

# The tagging API (and ec2 describe-tags) keep listing terminated instances and deleted EC2 resources
# for up to an hour; the resource's own describe call is the truth.
current_state() {
  local region="$1" kind="$2" id="$3" out
  case "$kind" in
    kms:key) key_state "$region" "$id" ;;
    ec2:*)
      local type="${kind#ec2:}" call
      case "$type" in
        security-group) call=(describe-security-groups --group-ids) ;;
        elastic-ip) call=(describe-addresses --allocation-ids) ;;
        *) call=("describe-${type}s" "--${type}-ids") ;;
      esac
      if out="$(aws ec2 "${call[@]}" "$id" --region "$region" --output json 2>&1)"; then
        # A purged instance answers with no reservations instead of NotFound.
        jq -r 'if has("Reservations") then .Reservations[0].Instances[0].State.Name // "deleted" else "" end' <<<"$out"
      elif grep -q '\.NotFound' <<<"$out"; then
        echo deleted
      else
        echo unknown
      fi
      ;;
    *) echo "" ;;
  esac
}

# Prints one JSON object per resource found: {region, kind, id, name, state}.
inventory() {
  local region="$1"

  aws resourcegroupstaggingapi get-resources --region "$region" \
    --tag-filters Key=component,Values=smoke --output json |
    jq -c --arg region "$region" '.ResourceTagMappingList[] |
      (.ResourceARN | split(":")) as $arn |
      ($arn[5:] | join(":")) as $resource |
      {
        region: $region,
        kind: ($arn[2] + ":" + ($resource | split("/")[0])),
        id: ($resource | split("/") | last),
        name: (.Tags | map(select(.Key == "Name") | .Value) | first // ""),
        state: ""
      }
      | if $arn[2] == "s3" then .kind = "s3:bucket" else . end' |
    while read -r item; do
      jq -c --arg state "$(current_state "$region" "$(jq -r .kind <<<"$item")" "$(jq -r .id <<<"$item")")" \
        '.state = $state' <<<"$item"
    done

  aws ec2 describe-instances --region "$region" \
    --filters Name=instance-state-name,Values=pending,running,shutting-down,stopping,stopped --output json |
    jq -c --arg region "$region" ".Reservations[].Instances[] |
      {region: \$region, kind: \"ec2:instance\", id: .InstanceId, name: ($name_of), state: .State.Name}"

  aws ec2 describe-addresses --region "$region" --output json |
    jq -c --arg region "$region" ".Addresses[] |
      {region: \$region, kind: \"ec2:elastic-ip\", id: (.AllocationId // .PublicIp), name: ($name_of), state: \"\"}"

  aws rds describe-db-instances --region "$region" --output json |
    jq -c --arg region "$region" '.DBInstances[] |
      {region: $region, kind: "rds:db", id: .DBInstanceIdentifier, name: "", state: .DBInstanceStatus}'

  aws rds describe-db-snapshots --region "$region" --snapshot-type manual --output json |
    jq -c --arg region "$region" '.DBSnapshots[] |
      {region: $region, kind: "rds:snapshot", id: .DBSnapshotIdentifier, name: "", state: .Status}'

  # Retained automated backups outlive their instance unless it was deleted with delete_automated_backups.
  aws rds describe-db-instance-automated-backups --region "$region" --output json |
    jq -c --arg region "$region" '.DBInstanceAutomatedBackups[] |
      {region: $region, kind: "rds:automated-backup", id: .DBInstanceIdentifier, name: "", state: .Status}'

  aws secretsmanager list-secrets --region "$region" --output json |
    jq -c --arg region "$region" '.SecretList[] |
      {region: $region, kind: "secretsmanager:secret", id: .Name, name: "", state: ""}'

  # The tagging API does not list IAM roles; IAM is global, so check it once.
  if [ "$region" = us-east-1 ]; then
    aws iam list-roles --output json |
      jq -r '.Roles[] | select(.Path != "/aws-service-role/") | .RoleName' |
      while read -r role; do
        if aws iam list-role-tags --role-name "$role" --output json |
          jq -e '.Tags | any(.Key == "component" and .Value == "smoke")' >/dev/null; then
          jq -cn --arg region "$region" --arg id "$role" \
            '{region: $region, kind: "iam:role", id: $id, name: "", state: ""}'
        fi
      done
  fi

  aws kms list-aliases --region "$region" --output json |
    jq -r '.Aliases[] | select(.AliasName | startswith("alias/aws/") | not) | [.AliasName, (.TargetKeyId // "")] | @tsv' |
    while IFS=$'\t' read -r alias key_id; do
      state=""
      [ -n "$key_id" ] && state="$(key_state "$region" "$key_id")"
      jq -cn --arg region "$region" --arg id "$alias" --arg state "$state" \
        '{region: $region, kind: "kms:alias", id: $id, name: "", state: $state}'
    done
}

# Keeps only the resources that no expected component accounts for.
leftovers() {
  for region in "${regions[@]}"; do
    inventory "$region"
  done | jq -sc --argjson expected "$expected" '
    def network_kind: IN(.kind; "ec2:vpc", "ec2:subnet", "ec2:internet-gateway", "ec2:route-table", "ec2:security-group", "ec2:vpc-endpoint");
    def allowed:
      (.kind | startswith("kms:")) and .state == "PendingDeletion"
      or IN(.state; "terminated", "deleted")
      or ($expected | index("network")) and .region == "us-east-1" and network_kind
      or ($expected | index("artifacts")) and .kind == "s3:bucket" and (.id | startswith("smoke-artifacts-"))
      or ($expected | index("latency")) and (.name | startswith("smoke-latency"))
        and (network_kind or IN(.kind; "ec2:security-group-rule", "ec2:instance", "ec2:volume", "ec2:elastic-ip"));
    map(select(allowed | not)) | unique'
}

found="$(leftovers)"
if [ "$found" != "[]" ]; then
  # The tagging API lags deletions by a few seconds to minutes.
  sleep 60
  found="$(leftovers)"
fi

if [ "$found" != "[]" ]; then
  echo "unexpected resources in staging (expected: ${*:-nothing}):" >&2
  jq -r '.[] | "\(.region)\t\(.kind)\t\(.id)\t\(.name)\t\(.state)"' <<<"$found" >&2
  exit 1
fi
echo "staging holds only: ${*:-nothing}"

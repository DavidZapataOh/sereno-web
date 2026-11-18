#!/usr/bin/env bash
# Stops an apply whose plan deletes or replaces a resource that holds data, keys or a public
# address: the database, KMS keys and replicas, the key store table, buckets, the Elastic IP and
# the Temporal namespace. Reads the JSON of `terraform show -json <planfile>`.
# Usage: guard-destructive.sh <plan.json>
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $(basename "$0") <plan.json>" >&2; exit 2; }

guarded='["aws_db_instance","aws_kms_key","aws_kms_replica_key","aws_dynamodb_table","aws_s3_bucket","aws_eip","temporalcloud_namespace"]'

# Replacements show as ["delete","create"] or ["create","delete"]; both contain "delete".
destroyed="$(jq -r --argjson guarded "$guarded" '
  (.resource_changes // [])[]
  | select((.type as $t | $guarded | index($t)) and (.change.actions | index("delete")))
  | .address
' "$1")"

if [ -n "$destroyed" ]; then
  echo "The plan deletes or replaces guarded resources:" >&2
  printf '%s\n' "$destroyed" | sed 's/^/  /' >&2
  exit 1
fi

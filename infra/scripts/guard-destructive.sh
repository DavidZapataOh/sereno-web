#!/usr/bin/env bash
# Stops an apply whose plan deletes or replaces a resource that holds data, keys, identities or a
# public address: the database, KMS keys and replicas, the key store table, buckets, the Elastic IP,
# secrets (the codec key's id is written into every encrypted payload), Sentry projects, the
# Temporal namespace and service accounts (the rotator's key is bound to its account), and backup
# vaults and their locks (removing a lock during its grace days ends the backups' immutability).
# Reads the JSON of `terraform show -json <planfile>` from a file, or from stdin with "-".
# Usage: guard-destructive.sh <plan.json|->
set -euo pipefail

[ $# -eq 1 ] && [ -n "$1" ] || { echo "usage: $(basename "$0") <plan.json|->" >&2; exit 2; }

guarded='[
  "aws_db_instance", "aws_kms_key", "aws_kms_replica_key", "aws_dynamodb_table", "aws_s3_bucket",
  "aws_eip", "aws_secretsmanager_secret", "sentry_project", "temporalcloud_namespace",
  "temporalcloud_service_account", "aws_backup_vault", "aws_backup_vault_lock_configuration"
]'

# `input` fails on empty input and the type check on anything but a plan, so the guard fails closed.
# Replacements show as ["delete","create"] or ["create","delete"] and deposed objects as ["delete"];
# all contain "delete". A removed block with destroy = false shows as ["forget"] and is safe.
# shellcheck disable=SC2016 # jq variables, not shell ones
filter='input
  | if type == "object" and has("format_version") then . else error("not a Terraform plan in JSON") end
  | (.resource_changes // [])[]
  | select((.type as $t | $guarded | index($t)) and (.change.actions | index("delete")))
  | .address + (if .deposed then " (deposed \(.deposed))" else "" end)'

if [ "$1" = - ]; then
  destroyed="$(jq -rn --argjson guarded "$guarded" "$filter")"
else
  destroyed="$(jq -rn --argjson guarded "$guarded" "$filter" "$1")"
fi

if [ -n "$destroyed" ]; then
  echo "The plan deletes or replaces guarded resources:" >&2
  printf '%s\n' "$destroyed" | sed 's/^/  /' >&2
  exit 1
fi

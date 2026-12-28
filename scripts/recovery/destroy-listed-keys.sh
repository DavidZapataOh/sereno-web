#!/usr/bin/env bash
# Destroys again, in a key store table restored from a copy, the keys of everybody listed under destroyed-keys/ in
# the documents bucket (crates/vault, KeyAdmin). Run it before anything is served from the restored table. It reads
# the table once, whatever the size of the list, and running it again does no harm.
# Exits 0 when none of the listed people has a key left, 1 on any error and 2 on bad arguments.
# Usage: destroy-listed-keys.sh <documents-bucket> <table> <region>
set -euo pipefail

[ $# -eq 3 ] || { echo "usage: $(basename "$0") <documents-bucket> <table> <region>" >&2; exit 2; }
bucket="$1" table="$2" region="$3"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

aws s3api list-objects-v2 --bucket "$bucket" --prefix destroyed-keys/ --region "$region" --output json >"$work/list.json"
jq -r '.Contents[]?.Key' "$work/list.json" >"$work/listed"
if grep -Evx 'destroyed-keys/[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}' "$work/listed" >&2; then
  echo "the names above are not a person's: nothing was destroyed" >&2
  exit 1
fi

aws dynamodb scan --table-name "$table" --consistent-read --projection-expression "#id, #kind" \
  --expression-attribute-names '{"#id": "branch-key-id", "#kind": "type"}' --region "$region" --output json >"$work/rows.json"
jq -c --rawfile listed "$work/listed" '
  ($listed / "\n" | map(select(. != "") | {(ltrimstr("destroyed-keys/")): true}) | add // {}) as $gone
  | .Items[] | select($gone[."branch-key-id".S])' "$work/rows.json" >"$work/keys"
while read -r key; do
  aws dynamodb delete-item --table-name "$table" --key "$key" --region "$region" </dev/null >/dev/null
done <"$work/keys"
echo "$(($(wc -l <"$work/listed"))) people listed, $(($(wc -l <"$work/keys"))) rows destroyed"

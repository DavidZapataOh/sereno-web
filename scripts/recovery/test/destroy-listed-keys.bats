#!/usr/bin/env bats
# destroy-listed-keys.sh against a fake AWS CLI that keeps the bucket's list and the table's keys in files.

bats_require_minimum_version 1.5.0

setup() {
  script="$BATS_TEST_DIRNAME/../destroy-listed-keys.sh"
  export CALLS="$BATS_TEST_TMPDIR/calls" LISTED="$BATS_TEST_TMPDIR/listed" ROWS="$BATS_TEST_TMPDIR/rows"
  export PATH="$BATS_TEST_TMPDIR/bin:$PATH"
  ana=0192f0c4-0000-7000-8000-00000000000a luis=0192f0c4-0000-7000-8000-00000000000b
  mkdir -p "$BATS_TEST_TMPDIR/bin"
  : >"$CALLS"
  echo "destroyed-keys/$ana" >"$LISTED"
  printf '%s %s\n' "$ana" branch:ACTIVE "$ana" branch:version:1 "$ana" beacon:ACTIVE "$luis" branch:ACTIVE >"$ROWS"
  cat >"$BATS_TEST_TMPDIR/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf 'aws %s\n' "$*" >>"$CALLS"
[[ -z "${FAKE_FAILS:-}" || "$*" != *"$FAKE_FAILS"* ]] || { echo "AccessDenied" >&2; exit 254; }
case "$1 $2" in
  "s3api list-objects-v2") [ ! -s "$LISTED" ] || jq -Rn '{Contents: [inputs | {Key: .}]}' "$LISTED" ;;
  "dynamodb scan") jq -Rn '{Items: [inputs / " " | {"branch-key-id": {S: .[0]}, type: {S: .[1]}}]}' "$ROWS" ;;
  "dynamodb delete-item")
    while [ "$1" != --key ]; do shift; done
    row="$(jq -r '"\(."branch-key-id".S) \(.type.S)"' <<<"$2")"
    grep -vxF "$row" "$ROWS" >"$ROWS.new"
    mv "$ROWS.new" "$ROWS" ;;
  *) echo "unexpected: aws $*" >&2; exit 1 ;;
esac
FAKE
  chmod +x "$BATS_TEST_TMPDIR/bin/aws"
}

destroy() { run --separate-stderr "$script" documents sereno-keystore us-east-2; }

@test "whoever is on the list loses every key and nobody else does" {
  destroy
  [ "$status" -eq 0 ]
  [ "$(cat "$ROWS")" = "$luis branch:ACTIVE" ]
  [ "$output" = "1 people listed, 3 rows destroyed" ]
  run grep -v -- '--region us-east-2' "$CALLS"
  [ "$status" -eq 1 ]
}

@test "again, or with an empty list, it destroys nothing" {
  destroy
  destroy
  [ "$status" -eq 0 ]
  [ "$output" = "1 people listed, 0 rows destroyed" ]
  : >"$LISTED"
  destroy
  [ "$status" -eq 0 ]
  [ "$output" = "0 people listed, 0 rows destroyed" ]
  [ "$(cat "$ROWS")" = "$luis branch:ACTIVE" ]
}

@test "a list, a table or a deletion that fails is told as a failure" {
  for call in list-objects-v2 scan delete-item; do
    export FAKE_FAILS="$call"
    destroy
    [ "$status" -ne 0 ]
    [ -z "$output" ]
  done
}

@test "a name that is not a person's stops it before anything is destroyed" {
  echo "destroyed-keys/ana" >>"$LISTED"
  destroy
  [ "$status" -eq 1 ]
  [[ "$stderr" == *"destroyed-keys/ana"* ]]
  [ "$(wc -l <"$ROWS")" -eq 4 ]
}

@test "it needs the three arguments" {
  run --separate-stderr "$script" documents sereno-keystore
  [ "$status" -eq 2 ]
  [ ! -s "$CALLS" ]
}

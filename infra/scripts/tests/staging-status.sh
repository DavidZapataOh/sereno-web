#!/usr/bin/env bash
# Runs staging-status.sh against a fake `aws` that serves a saved state, the host's tags and the ledger.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../staging-status.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
if [ -n "${FAKE_DENY:-}" ]; then
  echo "An error occurred (AccessDenied) when calling the operation: Access Denied" >&2
  exit 254
fi
case "$1 $2" in
  "s3api get-object")
    [ "$3 $4" = "--bucket sereno-tfstate-333333333333" ] || exit 1
    case "$6" in
      staging.tfstate) file="$FAKE_STATE" ;;
      staging/ledger.jsonl) file="$FAKE_LEDGER" ;;
      *) exit 1 ;;
    esac
    if [ ! -f "$file" ]; then
      echo "An error occurred (NoSuchKey) when calling the GetObject operation: The specified key does not exist." >&2
      exit 254
    fi
    cp "$file" "$7"
    echo '{"ETag": "\"1\""}'
    ;;
  "ec2 describe-tags")
    [ "$*" = "ec2 describe-tags --filters Name=resource-id,Values=i-0123456789abcdef0 Name=key,Values=sereno:expires-at --output json" ] || exit 1
    if [ -n "${FAKE_TAG:-}" ]; then
      printf '{"Tags": [{"Key": "sereno:expires-at", "ResourceId": "i-0123456789abcdef0", "ResourceType": "instance", "Value": "%s"}]}\n' "$FAKE_TAG"
    else
      echo '{"Tags": []}'
    fi
    ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log"
export FAKE_STATE="$work/staging.tfstate"
export FAKE_LEDGER="$work/ledger.jsonl"
export NOW=2026-11-17T12:00:00Z
bucket=sereno-tfstate-333333333333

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
  rm -f "$FAKE_STATE" "$FAKE_LEDGER"
  : >"$FAKE_AWS_LOG"
  unset FAKE_TAG FAKE_DENY
}

# state <resource...>: a state holding managed resources of these types; the instance gets a fixed id.
state() {
  jq -n --args '{version: 4, resources: [$ARGS.positional[] | {
      mode: "managed", type: ., name: "host", module: "module.platform.module.host[0]",
      instances: [{attributes: {id: (if . == "aws_instance" then "i-0123456789abcdef0" else "x-1" end)}}]}]}' \
    "$@" >"$FAKE_STATE"
}

run() {
  out="$(bash "$script" "$@" 2>"$work/stderr")"
  status=$?
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ]; then
    report ok
  else
    report no "$3: expected exit $1 and [$2], got exit $status and [$out] ($(cat "$work/stderr"))"
  fi
}

reset
run "$bucket"
expect 0 down "no state yet: staging was never brought up"

reset
state
run "$bucket"
expect 0 down "an empty state after down"

reset
jq -n '{version: 4, resources: [{mode: "data", type: "aws_caller_identity", name: "current", instances: [{attributes: {id: "1"}}]}]}' >"$FAKE_STATE"
run "$bucket"
expect 0 down "data sources alone are not a session"

reset
state aws_instance aws_db_instance
FAKE_TAG=2026-11-17T16:00:00Z run "$bucket"
expect 0 "up 2026-11-17T16:00:00Z" "a host whose expiry is ahead"

reset
state aws_instance aws_db_instance
FAKE_TAG=2026-11-17T11:59:59Z run "$bucket"
expect 0 "expired 2026-11-17T11:59:59Z" "a host whose expiry has passed"

reset
state aws_instance
FAKE_TAG=2026-11-17T12:00:00Z run "$bucket"
expect 0 "expired 2026-11-17T12:00:00Z" "a session ends at its expiry"

# Before up tags the host (or when its apply failed half way), the ledger holds the expiry.
reset
state aws_instance aws_db_instance
printf '%s\n' '{"up":"2026-11-17T10:00:00Z","down":null,"expires":"2026-11-17T14:00:00Z"}' >"$FAKE_LEDGER"
run "$bucket"
expect 0 "up 2026-11-17T14:00:00Z" "an untagged host takes the open session's expiry"

# A new up writes the ledger before its apply and tags the host after it: until then the host still
# carries the previous session's tag, and the later of the two expiries wins.
reset
state aws_instance aws_db_instance
printf '%s\n' '{"up":"2026-11-17T11:30:00Z","down":null,"expires":"2026-11-17T15:30:00Z"}' >"$FAKE_LEDGER"
FAKE_TAG=2026-11-17T11:00:00Z run "$bucket"
expect 0 "up 2026-11-17T15:30:00Z" "old expired tag + newer open ledger session reads as up"

reset
state aws_instance aws_db_instance
printf '%s\n' '{"up":"2026-11-17T08:00:00Z","down":null,"expires":"2026-11-17T09:00:00Z"}' >"$FAKE_LEDGER"
FAKE_TAG=2026-11-17T13:00:00Z run "$bucket"
expect 0 "up 2026-11-17T13:00:00Z" "a tag later than the ledger wins too"

reset
state aws_instance
printf '%s\n' '{"up":"2026-11-17T11:30:00Z","down":null,"expires":"2026-11-17T15:30:00Z"}' >"$FAKE_LEDGER"
FAKE_TAG=tomorrow run "$bucket"
expect 0 "up 2026-11-17T15:30:00Z" "an unreadable tag defers to a readable ledger"

# An up that failed before creating anything leaves its session open; once past its expiry the sweep
# closes it at that expiry. Before then it may be an up still applying, so it is left alone.
reset
state
printf '%s\n' '{"up":"2026-11-17T06:00:00Z","down":null,"expires":"2026-11-17T10:00:00Z"}' >"$FAKE_LEDGER"
run "$bucket"
expect 0 "abandoned 2026-11-17T10:00:00Z" "an expired open session without resources is abandoned"

reset
printf '%s\n' '{"up":"2026-11-17T11:50:00Z","down":null,"expires":"2026-11-17T15:50:00Z"}' >"$FAKE_LEDGER"
run "$bucket"
expect 0 down "an open session still within its time may be an up in progress"

reset
printf '%s\n' '{"up":"2026-11-17T06:00:00Z","down":null,"expires":"2026-11-17T10:00:00Z"}' >"$FAKE_LEDGER"
run "$bucket"
expect 0 "abandoned 2026-11-17T10:00:00Z" "the first up, failed before writing any state, is abandoned too"

reset
state aws_db_instance
printf '%s\n' '{"up":"2026-11-17T06:00:00Z","down":null,"expires":"2026-11-17T10:00:00Z"}' >"$FAKE_LEDGER"
run "$bucket"
expect 0 "expired 2026-11-17T10:00:00Z" "resources without a host expire with the open session"

reset
state aws_db_instance
run "$bucket"
expect 0 "expired unknown" "resources nobody opened a session for are taken down"

reset
state aws_instance
FAKE_TAG=tomorrow run "$bucket"
expect 0 "expired unknown" "an unreadable expiry is taken down, not left running"

reset
state aws_instance
FAKE_DENY=1 run "$bucket"
expect 2 "" "a read error is not 'down'"

reset
printf 'not json' >"$FAKE_STATE"
run "$bucket"
expect 2 "" "a state that is not JSON"

reset
run
expect 2 "" "without a bucket"

reset
state aws_instance
NOW=noon FAKE_TAG=2026-11-17T16:00:00Z run "$bucket"
expect 2 "" "NOW that is not an ISO 8601 UTC time"

echo "$passed passed"
[ "$failed" -eq 0 ]

#!/usr/bin/env bash
# Runs staging-ledger.sh against a fake `aws` that keeps the ledger in a directory and honours
# S3's conditional writes (If-Match / If-None-Match).
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../staging-ledger.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
# aws s3api get-object|put-object --bucket <b> --key <k> [<outfile>] [--body <f>] [--if-match <etag>] [--if-none-match '*']
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
[ "$1" = s3api ] || exit 1
op="$2"
shift 2
bucket="" key="" body="" if_match="" if_none_match="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --bucket) bucket="$2"; shift 2 ;;
    --key) key="$2"; shift 2 ;;
    --body) body="$2"; shift 2 ;;
    --if-match) if_match="$2"; shift 2 ;;
    --if-none-match) if_none_match="$2"; shift 2 ;;
    --*) exit 1 ;;
    *) out="$1"; shift ;;
  esac
done
[ "$bucket" = sereno-tfstate-333333333333 ] && [ "$key" = staging/ledger.jsonl ] || exit 1
object="$FAKE_S3/object"
etag() { printf '"%s"' "$(cksum <"$object" | cut -d' ' -f1)"; }
if [ -n "${FAKE_S3_DENY:-}" ] || { [ -n "${FAKE_S3_DENY_PUT:-}" ] && [ "$op" = put-object ]; }; then
  echo "An error occurred (AccessDenied) when calling the ${op} operation: Access Denied" >&2
  exit 254
fi
case "$op" in
  get-object)
    if [ ! -f "$object" ]; then
      echo "An error occurred (NoSuchKey) when calling the GetObject operation: The specified key does not exist." >&2
      exit 254
    fi
    cp "$object" "$out"
    printf '{"ETag": "%s"}\n' "$(etag | sed 's/"/\\"/g')"
    ;;
  put-object)
    # A writer that slipped in between this caller's read and write, FAKE_S3_RACES times.
    if [ "${FAKE_S3_RACES:-0}" -gt "$(cat "$FAKE_S3/races" 2>/dev/null || echo 0)" ]; then
      echo $(($(cat "$FAKE_S3/races" 2>/dev/null || echo 0) + 1)) >"$FAKE_S3/races"
      printf '%s\n' '{"up":"2026-11-17T11:00:00Z","down":"2026-11-17T11:30:00Z"}' >>"$object"
    fi
    if [ -n "$if_none_match" ] && [ -f "$object" ]; then
      echo "An error occurred (PreconditionFailed) when calling the PutObject operation: At least one of the pre-conditions you specified did not hold" >&2
      exit 254
    fi
    if [ -n "$if_match" ] && { [ ! -f "$object" ] || [ "$(etag)" != "$if_match" ]; }; then
      echo "An error occurred (PreconditionFailed) when calling the PutObject operation: At least one of the pre-conditions you specified did not hold" >&2
      exit 254
    fi
    [ -n "$if_match" ] || [ -n "$if_none_match" ] || exit 1
    cp "$body" "$object"
    echo '{}'
    ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log"
export FAKE_S3="$work/s3"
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

# check <description> <command...>: passes when the command succeeds.
check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

reset() {
  rm -rf "$FAKE_S3"
  mkdir "$FAKE_S3"
  : >"$FAKE_AWS_LOG"
  unset FAKE_S3_RACES FAKE_S3_DENY FAKE_S3_DENY_PUT
}

seed() {
  cat >"$FAKE_S3/object"
}

run() {
  out="$(bash "$script" "$@" 2>"$work/stderr")"
  status=$?
}

ledger() {
  cat "$FAKE_S3/object" 2>/dev/null
}

expect() {
  if [ "$status" -eq "$1" ] && [ "$out" = "$2" ] && [ "$(ledger)" = "$3" ]; then
    report ok
  else
    report no "$4: expected exit $1, output [$2] and ledger [$3]; got exit $status, [$out] and [$(ledger)] ($(cat "$work/stderr"))"
  fi
}

reset
run show "$bucket"
expect 0 "" "" "a ledger not yet written reads as empty"

reset
run open "$bucket" 4
expect 0 2026-11-17T16:00:00Z '{"up":"2026-11-17T12:00:00Z","down":null,"expires":"2026-11-17T16:00:00Z"}' \
  "the first session creates the ledger and prints its expiry"
check "the first write only creates the ledger, never replaces one" grep -q -- "--if-none-match \*" "$FAKE_AWS_LOG"

reset
seed <<'EOF'
{"up":"2026-11-02T09:00:00Z","down":"2026-11-02T17:00:00Z"}
EOF
run open "$bucket" 8 "release candidate review"
expect 0 2026-11-17T20:00:00Z '{"up":"2026-11-02T09:00:00Z","down":"2026-11-02T17:00:00Z"}
{"up":"2026-11-17T12:00:00Z","down":null,"expires":"2026-11-17T20:00:00Z","reason":"release candidate review"}' \
  "a session over budget keeps its reason"

reset
seed <<'EOF'
{"up":"2026-11-17T09:00:00Z","down":null,"expires":"2026-11-17T13:00:00Z"}
EOF
run open "$bucket" 2
expect 0 2026-11-17T14:00:00Z '{"up":"2026-11-17T09:00:00Z","down":"2026-11-17T12:00:00Z","expires":"2026-11-17T13:00:00Z"}
{"up":"2026-11-17T12:00:00Z","down":null,"expires":"2026-11-17T14:00:00Z"}' \
  "bringing up a running staging closes the open session, so no hour counts twice"

reset
seed <<'EOF'
{"up":"2026-11-02T09:00:00Z","down":"2026-11-02T17:00:00Z"}
{"up":"2026-11-17T09:00:00Z","down":null,"expires":"2026-11-17T13:00:00Z"}
EOF
run expires "$bucket"
expect 0 2026-11-17T13:00:00Z "$(ledger)" "the open session's expiry"

run close "$bucket"
expect 0 "" '{"up":"2026-11-02T09:00:00Z","down":"2026-11-02T17:00:00Z"}
{"up":"2026-11-17T09:00:00Z","down":"2026-11-17T12:00:00Z","expires":"2026-11-17T13:00:00Z"}' \
  "down closes the open session at NOW"
check "a rewrite names the ETag it read" grep -q -- '--if-match "' "$FAKE_AWS_LOG"

run expires "$bucket"
expect 0 "" "$(ledger)" "no expiry once every session is closed"

: >"$FAKE_AWS_LOG"
before="$(ledger)"
run close "$bucket"
expect 0 "" "$before" "closing a closed ledger changes nothing"
check "an unchanged ledger is not rewritten" test "$(grep -c put-object "$FAKE_AWS_LOG")" -eq 0

reset
run close "$bucket"
expect 0 "" "" "closing a ledger never written does not create it"

reset
seed <<'EOF'
{"up":"2026-11-17T06:00:00Z","down":null,"expires":"2026-11-17T10:00:00Z"}
EOF
run close "$bucket" 2026-11-17T10:00:00Z
expect 0 "" '{"up":"2026-11-17T06:00:00Z","down":"2026-11-17T10:00:00Z","expires":"2026-11-17T10:00:00Z"}' \
  "an abandoned session closes at the time given"
run close "$bucket" 10am
expect 2 "" "$(ledger)" "a close time that is not an ISO 8601 UTC time"

reset
seed <<'EOF'
{"up":"2026-11-17T09:00:00Z","down":null,"expires":"2026-11-17T13:00:00Z"}
EOF
export FAKE_S3_RACES=1
run close "$bucket"
expect 0 "" '{"up":"2026-11-17T09:00:00Z","down":"2026-11-17T12:00:00Z","expires":"2026-11-17T13:00:00Z"}
{"up":"2026-11-17T11:00:00Z","down":"2026-11-17T11:30:00Z"}' \
  "a concurrent write is read again, never overwritten"

reset
seed <<'EOF'
{"up":"2026-11-17T09:00:00Z","down":null,"expires":"2026-11-17T13:00:00Z"}
EOF
export FAKE_S3_RACES=99
run close "$bucket"
check "endless conflicts give up with exit 2, got $status" test "$status" -eq 2

reset
seed <<'EOF'
{"up":"2026-11-17T09:00:00Z","down":null,"expires":"2026-11-17T13:00:00Z"}
EOF
export FAKE_S3_DENY=1
before="$(ledger)"
run show "$bucket"
expect 2 "" "$before" "a read error is not an empty ledger"
run open "$bucket" 4
expect 2 "" "$before" "nor is it while opening"

reset
export FAKE_S3_DENY_PUT=1
run open "$bucket" 4
expect 2 "" "" "a write error stops at once"
check "a write error is not retried as a conflict" test "$(grep -c put-object "$FAKE_AWS_LOG")" -eq 1

reset
seed <<'EOF'
not json
EOF
run open "$bucket" 4
expect 2 "" "not json" "a corrupt ledger is left for a person to fix"

reset
run open "$bucket" 0
expect 2 "" "" "hours below 1"
run open "$bucket" 9
expect 2 "" "" "hours above 8"
run open "$bucket" four
expect 2 "" "" "hours that are not a number"
run show
expect 2 "" "" "without a bucket"
run start "$bucket"
expect 2 "" "" "an unknown command"
NOW=yesterday run open "$bucket" 4
expect 2 "" "" "NOW that is not an ISO 8601 UTC time"

echo "$passed passed"
[ "$failed" -eq 0 ]

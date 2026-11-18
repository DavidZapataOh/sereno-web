#!/usr/bin/env bash
# Runs revoke-temporal-keys.sh against a fake `aws` that plays Secrets Manager and a fake `curl` that
# plays the Temporal Cloud Ops API.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../revoke-temporal-keys.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin" "$work/values" "$work/keys"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$FAKE_AWS_LOG"
args=("$@")
arg() {
  local i
  for i in "${!args[@]}"; do
    [ "${args[$i]}" != "$1" ] || { echo "${args[$((i + 1))]}"; return; }
  done
}
secret="$(arg --secret-id)"
case "$1 $2" in
  "secretsmanager list-secret-version-ids")
    [[ " $* " == *" --include-deprecated "* ]] || exit 1
    if [ -n "${FAKE_LIST_ERROR:-}" ]; then
      echo "An error occurred ($FAKE_LIST_ERROR) when calling the ListSecretVersionIds operation: $secret" >&2
      exit 254
    fi
    cat "$FAKE_VERSIONS"
    ;;
  "secretsmanager get-secret-value")
    if [ "$secret" = "$FAKE_ROTATOR_SECRET" ]; then
      printf '%s\n' "$FAKE_ROTATOR_KEY"
      exit 0
    fi
    file="$FAKE_VALUES/$(arg --version-id)"
    if [ ! -f "$file" ]; then
      echo "An error occurred (ResourceNotFoundException) when calling the GetSecretValue operation: Secrets Manager can't find the specified secret value for VersionId" >&2
      exit 254
    fi
    cat "$file"
    ;;
  *) exit 1 ;;
esac
FAKE
cat >"$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
method=GET body="" header="" url="" connect="" max=""
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method="$2" && shift 2 ;;
    -o) body="$2" && shift 2 ;;
    -w) shift 2 ;;
    --connect-timeout) connect="$2" && shift 2 ;;
    --max-time) max="$2" && shift 2 ;;
    -H)
      [[ "$2" != @* ]] || header="${2#@}"
      printf 'header %s\n' "$2" >>"$FAKE_CURL_LOG"
      shift 2
      ;;
    -*) shift ;;
    *) url="$1" && shift ;;
  esac
done
printf '%s %s\n' "$method" "$url" >>"$FAKE_CURL_LOG"
# An endpoint that never answers: curl gives up at its limits (exit 28, status 000); without them it hangs.
if [ -n "${FAKE_STALL:-}" ]; then
  [ -n "$connect" ] && [ -n "$max" ] && [ "$max" -le 30 ] || sleep 10
  echo "curl: (28) Operation timed out after ${max:-?} milliseconds" >&2
  printf 000
  exit 28
fi
[ "$(cat "$header")" = "Authorization: Bearer $FAKE_ROTATOR_KEY" ] || { echo 401; exit 0; }
path="${url%%\?*}"
id="${path##*/}"
file="$FAKE_KEYS/$id"
respond() { printf '%s' "$2" >"$body"; printf '%s' "$1"; }
if [ ! -f "$file" ]; then
  respond 404 '{"code":5,"message":"api key not found"}'
elif [ "$method" = GET ]; then
  respond 200 "{\"apiKey\":{\"id\":\"$id\",\"resourceVersion\":\"rv-$id\",\"state\":\"$(cat "$file")\"}}"
elif [[ " ${FAKE_DELETE_FAIL:-} " == *" $id "* ]]; then
  respond 500 '{"code":13,"message":"internal"}'
else
  rm "$file"
  respond 200 '{"asyncOperation":{"id":"op"}}'
fi
FAKE
chmod +x "$work/bin/aws" "$work/bin/curl"

export PATH="$work/bin:$PATH"
export FAKE_AWS_LOG="$work/aws.log" FAKE_CURL_LOG="$work/curl.log"
export FAKE_VERSIONS="$work/versions.json" FAKE_VALUES="$work/values" FAKE_KEYS="$work/keys"
export FAKE_ROTATOR_SECRET=sereno/staging/temporal/rotator-api-key
export FAKE_ROTATOR_KEY=tmprl-rotator-not-a-real-key
secret=sereno/staging/temporal/api-key
token=tmprl-worker-not-a-real-token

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
  rm -f "$work"/values/* "$work"/keys/*
  : >"$FAKE_AWS_LOG"
  : >"$FAKE_CURL_LOG"
  echo '{"Versions": []}' >"$FAKE_VERSIONS"
  unset FAKE_LIST_ERROR FAKE_DELETE_FAIL
}

# versions <id=stage,stage|id=> ...: the secret's versions and their staging labels.
versions() {
  jq -n --args '{Versions: [$ARGS.positional[] | split("=") as [$id, $stages]
      | {VersionId: $id, VersionStages: ($stages | split(",") | map(select(. != "")))}]}' "$@" >"$FAKE_VERSIONS"
}

# stored <version> <key id>: the version's value, as the rotation function writes it.
stored() {
  printf '{"key_id":"%s","token":"%s-%s","expires_at":"2027-01-31T12:00:00Z"}' "$2" "$token" "$2" >"$FAKE_VALUES/$1"
}

# key <id> [state]: a key Temporal Cloud still has.
key() { echo "${2:-RESOURCE_STATE_ACTIVE}" >"$FAKE_KEYS/$1"; }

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

# check <description> <command...>: passes when the command succeeds.
check() {
  local description="$1"
  shift
  if "$@"; then report ok; else report no "$description"; fi
}

not() { ! "$@"; }
never_printed() { ! grep -q -- "$1" <<<"$out$(cat "$work/stderr")"; }
deleted() { grep -qx "DELETE https://saas-api.tmprl.cloud/cloud/api-keys/$1?resourceVersion=rv-$1" "$FAKE_CURL_LOG"; }

# Every stored key goes, whatever its version's labels: current, previous, pending, or none left.
reset
versions v1= v2=AWSPREVIOUS v3=AWSCURRENT v4=AWSPENDING v5=
stored v1 k1 && stored v2 k2 && stored v3 k3 && stored v4 k4
key k1 && key k2 && key k3 && key k4
run "$secret" "$FAKE_ROTATOR_SECRET"
expect 0 "revoked k1
revoked k2
revoked k3
revoked k4" "every key stored in the secret"
check "each key deleted at its resource version" deleted k1
check "k4 deleted" deleted k4
check "the worker tokens are never printed" never_printed "$token"
check "the rotator key is never printed" never_printed "$FAKE_ROTATOR_KEY"
if grep -q -- "$FAKE_ROTATOR_KEY" "$FAKE_CURL_LOG"; then report no "the rotator key reached curl's argv"; else report ok; fi
check "the Ops API version header" grep -qx 'header temporal-cloud-api-version: v0.27.0' "$FAKE_CURL_LOG"
check "versions without labels are listed" grep -q -- "list-secret-version-ids --secret-id $secret --include-deprecated" "$FAKE_AWS_LOG"

# A key stored twice is revoked once; a key already gone or being deleted needs no delete.
reset
versions v1=AWSPREVIOUS v2=AWSCURRENT v3=
stored v1 k1 && stored v2 k2 && stored v3 k2
key k2 RESOURCE_STATE_DELETING
run "$secret" "$FAKE_ROTATOR_SECRET"
expect 0 "gone k1
gone k2" "keys already deleted"
check "no delete for a key that is gone" test "$(grep -c '^DELETE' "$FAKE_CURL_LOG")" -eq 0
check "one read per key" test "$(grep -c '^GET' "$FAKE_CURL_LOG")" -eq 2

# Versions that never got a value, or hold no key secret, have nothing to revoke.
reset
versions v1=AWSPENDING v2=AWSCURRENT
printf '"%s"' "$token" >"$FAKE_VALUES/v2"
run "$secret" "$FAKE_ROTATOR_SECRET"
expect 0 "nothing to revoke" "no key stored"
check "a malformed value is not echoed" never_printed "$token"
check "the rotator key is not read when nothing is stored" not grep -q "$FAKE_ROTATOR_SECRET" "$FAKE_AWS_LOG"
check "Temporal is not called when nothing is stored" test ! -s "$FAKE_CURL_LOG"

# A staging that never came up, or was already destroyed, has no secret.
reset
FAKE_LIST_ERROR=ResourceNotFoundException run "$secret" "$FAKE_ROTATOR_SECRET"
expect 0 "nothing to revoke" "no secret"

reset
FAKE_LIST_ERROR=AccessDeniedException run "$secret" "$FAKE_ROTATOR_SECRET"
expect 2 "" "the versions cannot be listed"

# One failure does not stop the others, and names the key left behind.
reset
versions v1=AWSPREVIOUS v2=AWSCURRENT
stored v1 k1 && stored v2 k2
key k1 && key k2
FAKE_DELETE_FAIL=k1 run "$secret" "$FAKE_ROTATOR_SECRET"
expect 1 "failed k1 (HTTP 500)
revoked k2" "a delete that fails"
check "the other key is still revoked" deleted k2

# An id that is not a plain key id is never put into a URL.
reset
versions v1=AWSCURRENT
stored v1 '../namespaces'
run "$secret" "$FAKE_ROTATOR_SECRET"
expect 1 "failed ../namespaces (not a key id)" "a key id that would change the path"
check "no request for a malformed id" test ! -s "$FAKE_CURL_LOG"

# A Temporal Cloud that never answers: each request gives up within its limits and names the key left.
reset
versions v1=AWSPREVIOUS v2=AWSCURRENT
stored v1 k1 && stored v2 k2
key k1 && key k2
started=$SECONDS
FAKE_STALL=1 run "$secret" "$FAKE_ROTATOR_SECRET"
expect 1 "failed k1 (no answer from Temporal Cloud)
failed k2 (no answer from Temporal Cloud)" "an endpoint that stalls"
check "a stalled endpoint is given up on, not waited for" test $((SECONDS - started)) -lt 5

reset
versions v1=AWSCURRENT
stored v1 k1 && key k1
FAKE_ROTATOR_KEY="" run "$secret" "$FAKE_ROTATOR_SECRET"
expect 2 "" "an empty rotator key"

run "$secret"
expect 2 "" "without the rotator secret"

echo "$passed passed"
[ "$failed" -eq 0 ]

#!/usr/bin/env bash
# Runs latest-release.sh against a fake `aws` that serves a bucket listing and the SHA-256 files.
set -uo pipefail
cd "$(dirname "$0")" || exit 1

script="$PWD/../latest-release.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir "$work/bin" "$work/sha256"
cat >"$work/bin/aws" <<'FAKE'
#!/usr/bin/env bash
case "$*" in
  "s3api list-objects-v2 --bucket sereno-artifacts-333333333333 --prefix releases/api/ --output json")
    cat "$FAKE_LISTING"
    ;;
  "s3 cp s3://sereno-artifacts-333333333333/releases/api/"*"/api.sha256 -")
    version="${3#s3://sereno-artifacts-333333333333/releases/api/}"
    cat "$FAKE_SHA256/${version%/api.sha256}"
    ;;
  *) echo "unexpected: aws $*" >&2; exit 1 ;;
esac
FAKE
chmod +x "$work/bin/aws"

export PATH="$work/bin:$PATH"
export FAKE_LISTING="$work/listing.json"
export FAKE_SHA256="$work/sha256"
bucket=sereno-artifacts-333333333333
a=1111111111111111111111111111111111111111
b=2222222222222222222222222222222222222222
c=3333333333333333333333333333333333333333
hash_a=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
hash_b=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
hash_c=cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc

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

# listing <key> <last-modified> ...: the bucket's objects under releases/api/.
listing() {
  local objects=()
  while [ $# -gt 0 ]; do
    objects+=("$(jq -cn --arg key "$1" --arg at "$2" '{Key: $key, LastModified: $at, Size: 1}')")
    shift 2
  done
  jq -s '{Contents: ., RequestCharged: null}' <<<"${objects[*]:-}" >"$FAKE_LISTING"
}

# published <version> <sha256>: the release's .sha256 file, as build-release.sh writes it.
published() { echo "$2  api" >"$FAKE_SHA256/$1"; }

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

published "$a" "$hash_a"
published "$b" "$hash_b"
published "$c" "$hash_c"
published "drill-$c" "$hash_c"

listing "releases/api/$a/api" 2026-11-10T10:00:00Z "releases/api/$a/api.sha256" 2026-11-10T09:59:00Z
run "$bucket" api
expect 0 "$a $hash_a" "the only release"

listing "releases/api/$a/api" 2026-11-10T10:00:00Z "releases/api/$b/api" 2026-11-12T10:00:00Z \
  "releases/api/$c/api" 2026-11-11T10:00:00Z
run "$bucket" api
expect 0 "$b $hash_b" "the newest release by upload time, not by name"

listing "releases/api/$a/api" 2026-11-10T10:00:00Z "releases/api/drill-$c/api" 2026-11-12T10:00:00Z
run "$bucket" api
expect 0 "$a $hash_a" "a newer drill build is never the latest release"

listing "releases/api/$a/api" 2026-11-10T10:00:00Z "releases/api/$b/api.sha256" 2026-11-12T10:00:00Z \
  "releases/api/$b/api.sigstore.json" 2026-11-12T10:00:01Z "releases/api/$b/api.spdx.json" 2026-11-12T10:00:02Z
run "$bucket" api
expect 0 "$a $hash_a" "a release whose binary is not uploaded yet is skipped"

listing "releases/api/${a:1}/api" 2026-11-12T10:00:00Z "releases/api/ABCDEF0123456789ABCDEF0123456789ABCDEF01/api" 2026-11-12T10:00:00Z \
  "releases/api/$a/api" 2026-11-10T10:00:00Z
run "$bucket" api
expect 0 "$a $hash_a" "only full lowercase commit hashes are release versions"

listing "releases/api/drill-$c/api" 2026-11-12T10:00:00Z
run "$bucket" api
expect 1 "" "drill builds alone are no release"

echo '{"RequestCharged": null}' >"$FAKE_LISTING"
run "$bucket" api
expect 1 "" "an empty prefix has no release"

listing "releases/api/$a/api" 2026-11-10T10:00:00Z
echo "not a hash  api" >"$FAKE_SHA256/$a"
run "$bucket" api
expect 1 "" "a .sha256 without a SHA-256"
published "$a" "$hash_a"

run "$bucket"
expect 2 "" "a missing service"

run "$bucket" 'api/../x'
expect 2 "" "a service that is not a name"

echo "latest-release: $passed passed, $failed failed"
[ "$failed" -eq 0 ]

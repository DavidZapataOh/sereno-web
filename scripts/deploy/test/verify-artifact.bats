#!/usr/bin/env bats
# Runs verify-artifact.sh against releases signed as release.yml signs them: cosign signs the release
# statement ("<service> <version> <sha256>") with the release signing config and a local P-256 key, which
# gives the same ECDSA P-256 SHA-256 signature AWS KMS returns for the release key. Offline; needs cosign.

a=1111111111111111111111111111111111111111
b=2222222222222222222222222222222222222222

# release <key> <service> <version> <dir>: a signed release in <dir>, laid out as in the artifacts bucket.
release() {
  local key="$1" service="$2" version="$3" dir="$4"
  mkdir -p "$dir"
  { echo "$service $version"; head -c 2048 /dev/urandom; } >"$dir/$service"
  printf '%s %s %s\n' "$service" "$version" "$(shasum -a 256 "$dir/$service" | cut -d' ' -f1)" >"$dir/$service.release"
  COSIGN_PASSWORD=test cosign sign-blob --key "$KEYS/$key.key" --signing-config "$BATS_TEST_DIRNAME/../signing-config.json" \
    --bundle "$dir/$service.sigstore.json" "$dir/$service.release" >/dev/null 2>&1
}

# moved <from> <to> <service>: a release's files copied to another release path, renamed for <service>.
moved() {
  local from="$1" to="$2" service="$3" file
  mkdir -p "$to"
  for file in "$from"/*; do
    case "$file" in
      *.release) cp "$file" "$to/$service.release" ;;
      *.sigstore.json) cp "$file" "$to/$service.sigstore.json" ;;
      *) cp "$file" "$to/$service" ;;
    esac
  done
}

setup_file() {
  export KEYS="$BATS_FILE_TMPDIR"
  for name in release foreign; do
    openssl ecparam -name prime256v1 -genkey -noout -out "$KEYS/$name.ec.pem"
    openssl pkcs8 -topk8 -nocrypt -in "$KEYS/$name.ec.pem" -out "$KEYS/$name.key.pem"
    openssl ec -in "$KEYS/$name.ec.pem" -pubout -out "$KEYS/$name.pub" 2>/dev/null
    COSIGN_PASSWORD=test cosign import-key-pair --key "$KEYS/$name.key.pem" --output-key-prefix "$KEYS/$name" >/dev/null
  done
  release release api "$a" "$KEYS/releases/api/$a"
  release release worker "$a" "$KEYS/releases/worker/$a"
  release release api "drill-$a" "$KEYS/releases/api/drill-$a"
  release foreign api "$a" "$KEYS/foreign/api/$a"
}

setup() {
  script="$BATS_TEST_DIRNAME/../verify-artifact.sh"
  work="$BATS_TEST_TMPDIR/release"
  cp -R "$KEYS/releases/api/$a" "$work"
}

@test "accepts a release signed by the release key, at its own path" {
  run "$script" api "$a" "$work" "$KEYS/release.pub"

  [ "$status" -eq 0 ]
}

@test "agrees with cosign, which accepts the same statement offline" {
  run cosign verify-blob --key "$KEYS/release.pub" --bundle "$work/api.sigstore.json" \
    --insecure-ignore-tlog=true "$work/api.release"

  [ "$status" -eq 0 ]
}

@test "rejects a release signed by another key" {
  run "$script" api "$a" "$KEYS/foreign/api/$a" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a binary that is not the one signed" {
  echo >>"$work/api"

  run "$script" api "$a" "$work" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a statement that is not the one signed" {
  printf 'api %s %s\n' "$a" "$(shasum -a 256 "$work/api" | cut -d' ' -f1)" | tr a-f A-F >"$work/api.release"

  run "$script" api "$a" "$work" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a worker release under api/" {
  moved "$KEYS/releases/worker/$a" "$BATS_TEST_TMPDIR/api/$a" api

  run "$script" api "$a" "$BATS_TEST_TMPDIR/api/$a" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects an older release under a newer version's path" {
  moved "$KEYS/releases/api/$a" "$BATS_TEST_TMPDIR/api/$b" api

  run "$script" api "$b" "$BATS_TEST_TMPDIR/api/$b" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a drill build under its commit's path" {
  moved "$KEYS/releases/api/drill-$a" "$BATS_TEST_TMPDIR/api/$a" api

  run "$script" api "$a" "$BATS_TEST_TMPDIR/api/$a" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a bundle without a signature" {
  jq 'del(.messageSignature.signature)' "$KEYS/releases/api/$a/api.sigstore.json" >"$work/api.sigstore.json"

  run "$script" api "$a" "$work" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
}

@test "rejects a release missing any of its files" {
  for file in api api.release api.sigstore.json; do
    rm -rf "$work" && cp -R "$KEYS/releases/api/$a" "$work" && rm "$work/$file"
    run "$script" api "$a" "$work" "$KEYS/release.pub"
    [ "$status" -eq 2 ]
  done
}

@test "rejects a missing public key" {
  run "$script" api "$a" "$work" /nonexistent

  [ "$status" -eq 2 ]
}

@test "rejects a service or version that is not a name, and a wrong argument count" {
  run "$script" 'api/../x' "$a" "$work" "$KEYS/release.pub"
  [ "$status" -eq 2 ]
  run "$script" api '../x' "$work" "$KEYS/release.pub"
  [ "$status" -eq 2 ]
  run "$script" api "$a" "$work"
  [ "$status" -eq 2 ]
}

@test "never prints the bytes of a statement it could not verify" {
  printf 'api %s %s\n\033]0;forged\007\n' "$a" "$(shasum -a 256 "$work/api" | cut -d' ' -f1)" >"$work/api.release"

  run "$script" api "$a" "$work" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
  [[ "$output" != *forged* ]]
}

@test "never prints the bytes of a signed statement that names another release" {
  run "$script" api "$b" "$work" "$KEYS/release.pub"

  [ "$status" -eq 1 ]
  [[ "$output" != *"$a"* ]]
}

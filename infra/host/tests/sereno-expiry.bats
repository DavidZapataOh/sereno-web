#!/usr/bin/env bats
# Runs sereno-expiry.sh against fake curl (the instance metadata service), sereno-tls-backup and
# systemctl placed first on PATH.

setup() {
  script="$BATS_TEST_DIRNAME/../sereno-expiry.sh"
  fakes="$BATS_TEST_TMPDIR/bin"
  export CALLS="$BATS_TEST_TMPDIR/calls"
  export NOW=2026-11-17T12:00:00Z

  mkdir -p "$fakes"
  : >"$CALLS"
  # IMDSv2: a PUT for the token, then the tag with the token; FAKE_TAG unset answers 404.
  cat >"$fakes/curl" <<'FAKE'
#!/usr/bin/env bash
echo "curl $*" >>"$CALLS"
out=/dev/stdout
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -X | -H | -m | -w) shift 2 ;;
    http*) url="$1"; shift ;;
    *) shift ;;
  esac
done
case "$url" in
  http://169.254.169.254/latest/api/token) printf token-1 ;;
  http://169.254.169.254/latest/meta-data/tags/instance/sereno:expires-at)
    grep -q -- '-H X-aws-ec2-metadata-token: token-1' "$CALLS" || exit 22
    if [ -n "${FAKE_IMDS_DOWN:-}" ]; then printf 000; exit 7; fi
    if [ -z "${FAKE_TAG+x}" ]; then printf 404; exit 0; fi
    printf '%s' "$FAKE_TAG" >"$out"
    printf 200
    ;;
  *) exit 22 ;;
esac
FAKE
  cat >"$fakes/sereno-tls-backup" <<'FAKE'
#!/bin/sh
echo "sereno-tls-backup $*" >>"$CALLS"
exit "${FAKE_BACKUP_STATUS:-0}"
FAKE
  cat >"$fakes/systemctl" <<'FAKE'
#!/bin/sh
echo "systemctl $*" >>"$CALLS"
FAKE
  chmod +x "$fakes/curl" "$fakes/sereno-tls-backup" "$fakes/systemctl"
  PATH="$fakes:$PATH"
}

@test "a session still running is left alone" {
  FAKE_TAG=2026-11-17T12:00:01Z run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(grep -c '^systemctl\|^sereno-tls-backup' "$CALLS")" -eq 0 ]
}

@test "at its expiry the host backs up its certificates, then powers off and stops" {
  FAKE_TAG=2026-11-17T12:00:00Z run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(grep -v '^curl' "$CALLS")" = "sereno-tls-backup 
systemctl poweroff" ]
}

@test "a failed backup does not keep an expired host running" {
  FAKE_TAG=2026-11-17T11:00:00Z FAKE_BACKUP_STATUS=1 run bash "$script"

  grep -qx 'systemctl poweroff' "$CALLS"
}

@test "an unreadable expiry powers off rather than run unbounded" {
  FAKE_TAG=tomorrow run bash "$script"

  grep -qx 'systemctl poweroff' "$CALLS"
}

@test "an instance without the tag has no session to end" {
  unset FAKE_TAG
  run bash "$script"

  [ "$status" -eq 0 ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

@test "an unreachable metadata service changes nothing and fails the check" {
  FAKE_TAG=2026-11-17T11:00:00Z FAKE_IMDS_DOWN=1 run bash "$script"

  [ "$status" -ne 0 ]
  [ "$(grep -c '^systemctl' "$CALLS")" -eq 0 ]
}

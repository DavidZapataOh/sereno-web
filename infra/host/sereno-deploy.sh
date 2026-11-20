#!/usr/bin/env bash
# Installs a release from the artifacts bucket and puts it in service.
# Usage:
#   sereno-deploy api <version> <sha256>                   installs it and restarts the API's port with weight 100
#                                                          in /etc/caddy/weights.env on it
#   sereno-deploy worker <a|b> <version> <sha256>          installs it on that worker slot and starts it there, as
#                                                          its Build ID; sereno-worker-rollout then rolls it out
#   sereno-deploy install <api|worker> <version> <sha256>  installs it only
#   sereno-deploy install restore-validator <version> <sha256>
#                                                          installs it as /opt/sereno/restore-validator/current, which
#                                                          sereno-restore-validator runs; it has no unit
#   sereno-deploy canary api <version> <sha256>            installs it and moves the API's traffic to it through
#                                                          sereno-canary, whose result and exit status it returns
#   sereno-deploy rollback api                             finishes a canary that was killed (sereno-canary rollback)
#   sereno-deploy migrate api <version>                    runs its `api migrate` as the migrator database user
# Each instance runs /opt/sereno/<service>/<port or slot>/<service>, a link to an installed version, so a reboot
# starts what was serving. A worker version is installed with build.env, TEMPORAL_BUILD_ID=<version>, which its
# slot's unit reads through the same link. The binary, its signed statement and bundle are downloaded into a
# private directory, checked there (the SHA-256 given, and sereno-verify-artifact against the environment's
# public key in SSM /sereno/<env>/release-signing/public-key) and installed from it to
# /opt/sereno/<service>/<version>/.
# Exits 2 on bad arguments, 3 when the download does not have the SHA-256 or does not verify, 4 when the
# version is already installed with other bytes (in these three cases nothing on the host changes) and 5
# while another deploy runs. Redeploying installed bytes (a rollback) only moves the link and restarts.
set -euo pipefail

usage() { echo "usage: $(basename "$0") api <version> <sha256> | worker <a|b> <version> <sha256> | [install | canary] <api|worker> <version> <sha256> | install restore-validator <version> <sha256> | rollback api | migrate api <version>" >&2; exit 2; }

mode=deploy
case "${1:-}" in install | canary | rollback | migrate) mode="$1" && shift ;; esac
if [ "$mode" = rollback ]; then
  [ "$*" = api ] || usage
  exec 9>"${SERENO_DEPLOY_LOCK:-/run/sereno-deploy.lock}"
  flock -n 9 || { echo "another deploy is running" >&2; exit 5; }
  exec sereno-canary rollback
fi
if [ "$mode" = migrate ]; then
  [ $# -eq 2 ] && [ "$1" = api ] || usage
  version="$2"
  [[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
  [[ "$version" =~ ^(8081|8082)(\.new)?$ ]] && usage
  binary="${SERENO_ROOT:-/opt/sereno}/api/$version/api"
  [ -x "$binary" ] || { echo "api $version is not installed" >&2; exit 1; }
  exec 9>"${SERENO_DEPLOY_LOCK:-/run/sereno-deploy.lock}"
  flock -n 9 || { echo "another deploy is running" >&2; exit 5; }
  # The env and sandbox of sereno-api@, without AF_VSOCK; --wait returns the exit status, holding the lock.
  exec systemd-run --quiet --collect --wait --pipe --service-type=exec \
    --property=DynamicUser=yes --property=EnvironmentFile=/etc/sereno/env \
    --property=ProtectSystem=strict --property=ProtectHome=yes --property=PrivateTmp=yes \
    --property=PrivateDevices=yes --property=NoNewPrivileges=yes --property=CapabilityBoundingSet= \
    --property=ProtectKernelTunables=yes --property=ProtectControlGroups=yes \
    --property="RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX" --property=SystemCallArchitectures=native \
    --property=MemoryMax=512M --setenv=DATABASE_USER=migrator \
    "$binary" migrate
fi
slot=
if [ "$mode" = deploy ] && [ "${1:-}" = worker ]; then
  [ $# -eq 4 ] && [[ "$2" =~ ^(a|b)$ ]] || usage
  slot="$2"
  set -- "$1" "$3" "$4"
fi
[ $# -eq 3 ] || usage
service="$1" version="$2" sha256="$3"
case "$service" in api | worker | restore-validator) ;; *) usage ;; esac
[ "$mode" != canary ] || [ "$service" = api ] || usage
[ "$service" != restore-validator ] || [ "$mode" = install ] || usage
[[ "$version" =~ ^[0-9A-Za-z][0-9A-Za-z._-]*$ ]] || usage
# Port, slot and current links share the directory with the versions.
[[ "$version" =~ ^(8081|8082|a|b|current)(\.new)?$ ]] && usage
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || usage

if [ -z "${ARTIFACTS_BUCKET:-}" ]; then
  set -a
  # shellcheck source=/dev/null
  . /etc/sereno/deploy.env
  set +a
fi
root="${SERENO_ROOT:-/opt/sereno}/$service"

exec 9>"${SERENO_DEPLOY_LOCK:-/run/sereno-deploy.lock}"
flock -n 9 || { echo "another deploy is running" >&2; exit 5; }

# The instance a direct deploy restarts: the API port serving all traffic, or the worker slot given.
if [ "$mode" = deploy ]; then
  if [ "$service" = api ]; then
    if [ -e "${CANARY_STATE:-/var/lib/sereno/canary.state}" ]; then
      echo "an interrupted canary is left; run sereno-deploy rollback api first" >&2
      exit 1
    fi
    case "$(grep -E '^W808[12]=' "${CADDY_WEIGHTS:-/etc/caddy/weights.env}" | sort | paste -sd' ' -)" in
      "W8081=100 W8082=0") instance=8081 ;;
      "W8081=0 W8082=100") instance=8082 ;;
      *) echo "traffic is split between the API ports: a canary is running or was interrupted" >&2; exit 1 ;;
    esac
    unit="sereno-api@$instance.service"
  else
    instance="$slot" unit="sereno-worker@$slot.service"
  fi
fi

download="$(mktemp -d)"
trap 'rm -rf "$download"' EXIT
for file in "$service" "$service.release" "$service.sigstore.json"; do
  aws s3 cp "s3://$ARTIFACTS_BUCKET/releases/$service/$version/$file" "$download/$file" --only-show-errors
done
aws ssm get-parameter --name "/sereno/$SERENO_ENV/release-signing/public-key" --query Parameter.Value --output text \
  >"$download/release-signing.pem"

actual="$(sha256sum "$download/$service" | cut -d' ' -f1)"
if [ "$actual" != "$sha256" ]; then
  echo "checksum mismatch for $service $version: got $actual, want $sha256" >&2
  exit 3
fi
if ! sereno-verify-artifact "$service" "$version" "$download" "$download/release-signing.pem"; then
  echo "$service $version is not a release signed for $SERENO_ENV" >&2
  exit 3
fi

installed="$root/$version/$service"
if [ -e "$installed" ]; then
  if ! cmp -s "$download/$service" "$installed"; then
    echo "$service $version is already installed with other bytes; publish a new version" >&2
    exit 4
  fi
else
  mkdir -p "$root/$version"
  install -m 0755 "$download/$service" "$installed"
fi
# The worker polls as Build ID <version> of the Worker Deployment its unit names.
if [ "$service" = worker ]; then
  printf 'TEMPORAL_BUILD_ID=%s\n' "$version" >"$root/$version/build.env.new"
  chmod 0644 "$root/$version/build.env.new"
  mv "$root/$version/build.env.new" "$root/$version/build.env"
fi
rm -rf "$download"
trap - EXIT

case "$mode" in
  install)
    if [ "$service" = restore-validator ]; then
      ln -sfn "$version" "$root/current.new"
      python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$root/current.new" "$root/current"
    fi
    echo "$service $version is installed"
    ;;
  canary)
    exec sereno-canary "$version"
    ;;
  deploy)
    # rename(2) replaces the link in one step, so the unit never sees a missing binary.
    ln -sfn "$version" "$root/$instance.new"
    python3 -c 'import os, sys; os.replace(sys.argv[1], sys.argv[2])' "$root/$instance.new" "$root/$instance"
    # A worker slot also starts at boot; the API's ports are enabled by its canary.
    [ "$service" = api ] || systemctl enable "$unit"
    systemctl restart "$unit"
    echo "$service $version serves on $instance"
    ;;
esac

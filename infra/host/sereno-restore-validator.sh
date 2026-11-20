#!/usr/bin/env bash
# Validates the copy of the database an AWS Backup restore test created, with the restore validator that
# `sereno-deploy install restore-validator` installed, as an unprivileged transient unit with the services'
# environment and the API units' sandbox. EventBridge runs it through Run Command when a restore test completes.
# Usage: sereno-restore-validator --job-id <restore job id>
# Exits 2 on bad arguments, 1 when no validator is installed, and otherwise with the validator's status.
set -euo pipefail

[ $# -eq 2 ] && [ "$1" = --job-id ] && [[ "$2" =~ ^[0-9A-Za-z-]+$ ]] ||
  { echo "usage: $(basename "$0") --job-id <restore job id>" >&2; exit 2; }
binary="${SERENO_ROOT:-/opt/sereno}/restore-validator/current/restore-validator"
[ -x "$binary" ] || { echo "the restore validator is not installed" >&2; exit 1; }

exec systemd-run --quiet --collect --wait --pipe --service-type=exec \
  --property=DynamicUser=yes --property=EnvironmentFile=/etc/sereno/env \
  --property=ProtectSystem=strict --property=ProtectHome=yes --property=PrivateTmp=yes \
  --property=PrivateDevices=yes --property=NoNewPrivileges=yes --property=CapabilityBoundingSet= \
  --property=ProtectKernelTunables=yes --property=ProtectControlGroups=yes \
  --property="RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX" --property=SystemCallArchitectures=native \
  --property=MemoryMax=256M \
  "$binary" --job-id "$2"

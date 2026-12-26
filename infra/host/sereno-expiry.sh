#!/usr/bin/env bash
# Staging's backstop when the scheduled sweep cannot run: once the instance's sereno:expires-at tag
# (YYYY-MM-DDTHH:MM:SSZ, read from instance metadata) has passed, backs up Caddy's certificates and
# powers off; the instance stops (instance_initiated_shutdown_behavior) and the next `down` removes it.
# An unreadable expiry powers off too. Without the tag there is no session to end.
# NOW=YYYY-MM-DDTHH:MM:SSZ replaces the current time.
set -euo pipefail

imds=http://169.254.169.254/latest
# https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/work-with-tags-in-IMDS.html
token="$(curl -fsS -m 5 -X PUT -H 'X-aws-ec2-metadata-token-ttl-seconds: 60' "$imds/api/token")"
tag="$(mktemp)"
trap 'rm -f "$tag"' EXIT
code="$(curl -sS -m 5 -o "$tag" -w '%{http_code}' -H "X-aws-ec2-metadata-token: $token" \
  "$imds/meta-data/tags/instance/sereno:expires-at")"
case "$code" in
  200) expires="$(cat "$tag")" ;;
  404) echo "no sereno:expires-at tag; nothing to do"; exit 0 ;;
  *) echo "instance metadata answered $code" >&2; exit 1 ;;
esac

now="${NOW:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}"
# Same fixed-width UTC format on both sides, so the strings compare as times.
if [[ "$expires" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$ ]] && [[ "$expires" > "$now" ]]; then
  echo "session runs until $expires"
  exit 0
fi

echo "session expired at $expires; stopping the host"
sereno-tls-backup || echo "certificate backup failed; stopping anyway" >&2
systemctl poweroff

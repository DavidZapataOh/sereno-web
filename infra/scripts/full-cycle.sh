#!/usr/bin/env bash
# Brings staging up from nothing, checks it end to end and destroys it along the path staging.yml takes,
# then proves that nothing billable is left. Run it twice in a row: the second run must restore Caddy's
# certificates instead of asking Let's Encrypt again.
#   full-cycle.sh [--hours <1-8>] [--check-expiry]
#       One cycle. The session expires in <hours> (1 by default); --check-expiry also moves the host's
#       expiry to now and waits for its timer to power it off before the destroy.
#   full-cycle.sh port-closed <host> <port>
#       Exits 0 when nothing answers on the TCP port, 1 when something does.
#   full-cycle.sh inventory
#       Only the final proof: nothing tagged env=staging in us-east-1 or us-east-2 outside bootstrap, the
#       GitHub OIDC provider and the latency targets (component=smoke); KMS keys pending deletion are listed
#       apart; no IAM access keys in the member accounts.
# Locally it runs with AWS_PROFILE=sereno: the CLI reaches the member accounts through in-account.sh,
# Terraform through assume_role, and each provider token goes from ~/.config/sereno into the environment
# of the one command that needs it. With no profile it uses ambient credentials of the staging account
# and the tokens and TF_VAR_* already in the environment.
# Once the session is open, a failure takes staging down and runs the inventory before exiting.
# Exits 0 when every check passes, 1 when one fails and 2 on bad arguments, read errors or a staging
# that is not down to begin with.
set -euo pipefail

usage() { echo "usage: $(basename "$0") [--hours <1-8>] [--check-expiry] | port-closed <host> <port> | inventory" >&2; exit 2; }

command=cycle hours=1 check_expiry=false
if [ "${1:-}" = inventory ]; then
  [ $# -eq 1 ] || usage
  command=inventory
elif [ "${1:-}" = port-closed ]; then
  [ $# -eq 3 ] && [[ "$3" =~ ^[0-9]+$ ]] || usage
  command=port-closed probe_host="$2" probe_port="$3"
else
  while [ $# -gt 0 ]; do
    case "$1" in
      --hours)
        [ $# -ge 2 ] && [[ "$2" =~ ^[1-8]$ ]] || usage
        hours="$2"
        shift 2
        ;;
      --check-expiry) check_expiry=true && shift ;;
      *) usage ;;
    esac
  done
fi

# port_closed <host> <port>: curl ends with 7 (refused) or 28 (timed out) only when nothing answers. Any other
# result, an HTTP reply or a banner such as SSH's (which curl rejects as HTTP/0.9), means the port is open.
port_closed() {
  local code=0
  curl -sS --max-time 5 -o /dev/null "http://$1:$2/" 2>/dev/null || code=$?
  [ "$code" -eq 7 ] || [ "$code" -eq 28 ]
}

if [ "$command" = port-closed ]; then
  port_closed "$probe_host" "$probe_port" && exit 0
  exit 1
fi

case "${AWS_PROFILE:-}" in
  sereno) local_run=true ;;
  "") local_run=false ;;
  *) echo "AWS_PROFILE must be sereno, or unset with credentials of the staging account" >&2; exit 2 ;;
esac
export AWS_REGION=us-east-1

root="$(cd "$(dirname "$0")/../.." && pwd)"
scripts="$root/infra/scripts"
config="$HOME/.config/sereno"
domain=api.staging.sereno.finance
temporal_api=https://saas-api.tmprl.cloud
temporal_api_version=v0.27.0
# Outlive every session: the bootstrap root and the latency targets, which run on their own.
kept='["bootstrap", "github-oidc", "smoke"]'

work="$(mktemp -d)"
session_open=false
on_exit() {
  local code=$?
  if [ "$session_open" = true ]; then
    log "the cycle failed with staging up: taking it down"
    down || log "down failed: staging may still bill, run full-cycle.sh inventory after fixing it"
    inventory || true
    code=1
  fi
  rm -rf "$work"
  exit "$code"
}
trap on_exit EXIT
trap 'exit 130' INT TERM

log() { printf '%s %s\n' "$(date -u +%H:%M:%SZ)" "$*"; }
die() { log "error: $1" >&2; exit "${2:-1}"; }

failures=0
results=()
pass() { results+=("ok    $1"); log "ok: $1"; }
fail() { results+=("FAIL  $1"); failures=$((failures + 1)); log "FAIL: $1"; }

# as_account <prod|staging> <command...>: runs a command with credentials of a member account.
as_account() {
  local account="$1"
  shift
  if [ "$local_run" = true ]; then
    "$scripts/in-account.sh" "$account" -- "$@"
  else
    "$@"
  fi
}

# ec2_state <region> <arn>: the resource's own describe call, the truth where the tagging index lags (it
# keeps deleted EC2 resources for up to an hour): "deleted", an instance's state, or "exists".
ec2_state() {
  local region="$1" resource="${2#*:*:*:*:*:}" type id out call
  type="${resource%%/*}" id="${resource##*/}"
  case "$type" in
    security-group) call=(describe-security-groups --group-ids) ;;
    elastic-ip) call=(describe-addresses --allocation-ids) ;;
    *) call=("describe-${type}s" "--${type}-ids") ;;
  esac
  if out="$(as_account staging aws ec2 "${call[0]}" --region "$region" "${call[1]}" "$id" --output json 2>&1)"; then
    jq -r 'if has("Reservations") then .Reservations[0].Instances[0].State.Name // "deleted" else "exists" end' <<<"$out"
  elif grep -q '\.NotFound' <<<"$out"; then
    echo deleted
  else
    echo "$out" >&2
    return 1
  fi
}

# Nothing tagged env=staging may remain outside what outlives the sessions. Prints what is left and exits
# 1 when anything is, 2 when a read fails.
inventory() {
  local region arn component state out left=0 accounts account user keys
  for region in us-east-1 us-east-2; do
    as_account staging aws resourcegroupstaggingapi get-resources --region "$region" \
      --tag-filters Key=env,Values=staging --output json >"$work/resources.json" || return 2
    jq -r --argjson kept "$kept" '.ResourceTagMappingList[]
        | (.Tags | map(select(.Key == "component")) | first | .Value // "none") as $component
        | select($kept | index($component) | not) | "\(.ResourceARN) \($component)"' \
      "$work/resources.json" >"$work/candidates" || return 2
    while read -r arn component; do
      case "$arn" in
        arn:aws:kms:*)
          state="$(as_account staging aws kms describe-key --region "$region" --key-id "$arn" --output json |
            jq -r .KeyMetadata.KeyState)" || return 2
          # A multi-Region primary stays in PendingReplicaDeletion until its replicas are deleted.
          if [ "$state" = PendingDeletion ] || [ "$state" = PendingReplicaDeletion ]; then
            echo "pending deletion: $arn"
            continue
          fi
          ;;
        arn:aws:rds:*:snapshot:*)
          if ! out="$(as_account staging aws rds describe-db-snapshots --region "$region" \
            --db-snapshot-identifier "${arn##*:snapshot:}" --output json 2>&1)"; then
            grep -q DBSnapshotNotFound <<<"$out" || { echo "$out" >&2; return 2; }
            echo "deleted: $arn (still in the tagging index)"
            continue
          fi
          ;;
        arn:aws:ec2:*)
          state="$(ec2_state "$region" "$arn")" || return 2
          if [ "$state" = deleted ] || [ "$state" = terminated ]; then
            echo "deleted: $arn ($state, still in the tagging index)"
            continue
          fi
          ;;
      esac
      echo "left: $arn (component=$component)"
      left=$((left + 1))
    done <"$work/candidates"
  done

  accounts=(staging)
  [ "$local_run" = false ] || accounts+=(prod)
  for account in "${accounts[@]}"; do
    as_account "$account" aws iam list-users --output json >"$work/users.json" || return 2
    for user in $(jq -r '.Users[].UserName' "$work/users.json"); do
      keys="$(as_account "$account" aws iam list-access-keys --user-name "$user" --output json |
        jq '.AccessKeyMetadata | length')" || return 2
      if [ "$keys" -gt 0 ]; then
        echo "access keys: $keys for IAM user $user in $account"
        left=$((left + 1))
      fi
    done
  done

  if [ "$left" -eq 0 ]; then
    echo "inventory: empty"
  else
    echo "inventory: $left left"
    return 1
  fi
}

if [ "$command" = inventory ]; then
  code=0
  inventory || code=$?
  exit "$code"
fi

# Every write below goes to the account these credentials reach, so it must be staging's.
if [ "$local_run" = true ]; then
  account_id="$(aws organizations list-accounts --output json |
    jq -r '.Accounts[] | select(.Name == "sereno-staging") | .Id')"
else
  account_id="${AWS_ACCOUNT_ID_STAGING:-}"
  [ -n "$account_id" ] || die "AWS_ACCOUNT_ID_STAGING is not set" 2
fi
[[ "$account_id" =~ ^[0-9]{12}$ ]] || die "no staging account id" 2
caller="$(as_account staging aws sts get-caller-identity --query Account --output text)"
[ "$caller" = "$account_id" ] || die "the credentials reach account $caller, not the staging account $account_id" 2

for tool in terraform jq curl dig openssl git cosign; do
  command -v "$tool" >/dev/null || die "$tool is not installed" 2
done

if [ "$local_run" = true ]; then
  for file in cloudflare-api-token cloudflare-zone-id temporal-admin-api-key sentry-auth-token vercel-api-token; do
    [ -s "$config/$file" ] || die "missing $config/$file" 2
  done
  export TF_VAR_assume_role_arn="arn:aws:iam::$account_id:role/OrganizationAccountAccessRole"
  export TF_VAR_cloudflare_zone_id="${TF_VAR_cloudflare_zone_id:-$(<"$config/cloudflare-zone-id")}"
  export TF_VAR_sentry_dsns="${TF_VAR_sentry_dsns:-$(gh variable get SENTRY_DSNS_JSON)}"
else
  for name in TF_VAR_cloudflare_zone_id TF_VAR_sentry_dsns CLOUDFLARE_API_TOKEN TEMPORAL_CLOUD_API_KEY SENTRY_AUTH_TOKEN VERCEL_API_TOKEN; do
    [ -n "${!name:-}" ] || die "$name is not set" 2
  done
fi
export TF_IN_AUTOMATION=true TF_INPUT=false
state_bucket="sereno-tfstate-$account_id"
artifacts="sereno-artifacts-$account_id"

tf() {
  if [ "$local_run" = true ]; then
    CLOUDFLARE_API_TOKEN="$(<"$config/cloudflare-api-token")" \
      TEMPORAL_CLOUD_API_KEY="$(<"$config/temporal-admin-api-key")" \
      SENTRY_AUTH_TOKEN="$(<"$config/sentry-auth-token")" \
      VERCEL_API_TOKEN="$(<"$config/vercel-api-token")" \
      terraform -chdir="$root/infra/envs/staging" "$@"
  else
    terraform -chdir="$root/infra/envs/staging" "$@"
  fi
}

# The account admin key reads the service account's API keys from the Temporal Cloud Ops API; the
# header file keeps it out of every argv.
(
  umask 077
  if [ "$local_run" = true ]; then
    printf 'Authorization: Bearer %s\n' "$(<"$config/temporal-admin-api-key")"
  else
    printf 'Authorization: Bearer %s\n' "$TEMPORAL_CLOUD_API_KEY"
  fi >"$work/temporal.header"
)

on_host() { as_account staging "$scripts/ssm-run.sh" "$host" "$@"; }

secret_stages() {
  as_account staging aws secretsmanager describe-secret --secret-id sereno/staging/temporal/api-key \
    --output json | jq -c '.VersionIdsToStages // {}'
}

# rotation_idle <stages>: some version is current and none is pending outside current.
rotation_idle() {
  jq -e '(to_entries | any(.value | index("AWSCURRENT")))
    and (to_entries | all((.value | index("AWSPENDING")) == null or (.value | index("AWSCURRENT")) != null))' \
    <<<"$1" >/dev/null
}

# wait_rotation [version]: waits up to 5 minutes for rotation to finish, and for <version> to be current.
wait_rotation() {
  local version="${1:-}" stages deadline=$((SECONDS + 300))
  while :; do
    stages="$(secret_stages)"
    if rotation_idle "$stages" &&
      { [ -z "$version" ] || jq -e --arg v "$version" '.[$v] // [] | index("AWSCURRENT")' <<<"$stages" >/dev/null; }; then
      return 0
    fi
    [ "$SECONDS" -lt "$deadline" ] || { log "rotation did not finish: $stages"; return 1; }
    sleep 10
  done
}

# The key id stored under a stage of the workers' secret; the token never leaves the pipe.
stored_key_id() {
  as_account staging aws secretsmanager get-secret-value --secret-id sereno/staging/temporal/api-key \
    --version-stage "$1" --query SecretString --output text | jq -r .key_id
}

api_keys() {
  curl -fsS -H @"$work/temporal.header" -H "temporal-cloud-api-version: $temporal_api_version" \
    "$temporal_api/cloud/api-keys?ownerId=$service_account&ownerType=OWNER_TYPE_SERVICE_ACCOUNT&pageSize=100"
}

api_unit() { on_host 120 'systemctl show sereno-api@8081 -p InvocationID -p NRestarts | sort | paste -sd" " -'; }

down() {
  local code=0 started
  tf init -reconfigure -backend-config="$work/backend.tfbackend" -no-color >/dev/null || return 1
  host="$(tf output -json | jq -r '.host_instance_id.value // empty')" || return 1
  if [ -n "$host" ]; then
    on_host 300 sereno-tls-backup || code=$?
    case "$code" in
      0) ;;
      3) log "the host cannot run commands; its certificates were backed up while it ran" ;;
      *) log "warning: Caddy's certificates were not backed up" ;;
    esac
  fi
  # As staging.yml does: the keys go before the secret that names them; one left behind expires on its own.
  as_account staging "$scripts/revoke-temporal-keys.sh" sereno/staging/temporal/api-key \
    sereno/staging/temporal/rotator-api-key || log "warning: some Temporal API keys of the workers were not revoked"
  started=$SECONDS
  # One retry: a destroy can trip over a dependency AWS releases a moment later (an ENI, a grant).
  tf destroy -auto-approve -lock-timeout=30m -no-color || tf destroy -auto-approve -lock-timeout=30m -no-color || return 1
  destroy_seconds=$((SECONDS - started))
  as_account staging "$scripts/staging-ledger.sh" close "$state_bucket" || return 1
  session_open=false
  down_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}

# Preflight: nothing runs on a live staging, the rotator key must exist before the apply mints the first
# workers' key, and the month's budget must allow the session.
status="$(as_account staging "$scripts/staging-status.sh" "$state_bucket")"
[ "$status" = down ] || die "staging is $status; take it down first" 2
as_account staging aws secretsmanager describe-secret --secret-id sereno/staging/temporal/rotator-api-key \
  --output json | jq -e '.VersionIdsToStages // {} | any(.[]; index("AWSCURRENT"))' >/dev/null ||
  die "sereno/staging/temporal/rotator-api-key has no value: load it first (infra/README.md)" 2
as_account staging "$scripts/staging-ledger.sh" show "$state_bucket" >"$work/ledger.jsonl"
used="$("$scripts/staging-hours.sh" "$work/ledger.jsonl" "$(date -u +%Y-%m)" "$hours")" ||
  die "staging used $used of 40 hours this month; $hours more pass the budget" 2
log "staging used $used of 40 hours this month"
service_account="$(as_account staging aws s3 cp "s3://$state_bucket/staging-temporal.tfstate" - |
  jq -r .outputs.service_account_id.value)"
[[ "$service_account" =~ ^[0-9a-f]{32}$ ]] || die "no workers' service account in staging-temporal's state" 2

# The apply packages this zip: rebuild it when a commit to its inputs is newer than the file.
zip="$root/target/lambda/secret-rotation/bootstrap.zip"
zip_inputs=(rust-toolchain.toml Cargo.toml Cargo.lock crates services infra/build infra/scripts/build-lambda.sh)
[ -z "$(git -C "$root" status --porcelain -- "${zip_inputs[@]}")" ] ||
  die "the rotation function's sources have uncommitted changes" 2
changed="$(git -C "$root" log -1 --format=%ct -- "${zip_inputs[@]}")"
built="$(stat -f %m "$zip" 2>/dev/null || stat -c %Y "$zip" 2>/dev/null || echo 0)"
[ "$built" -ge "$changed" ] || "$scripts/build-lambda.sh" secret-rotation
log "rotation function zip sha256 $(shasum -a 256 "$zip" | cut -d' ' -f1)"

# The release is named after the commit it is built from, so its inputs must be committed.
version="$(git -C "$root" rev-parse HEAD)"
[ -z "$(git -C "$root" status --porcelain -- Cargo.toml Cargo.lock rust-toolchain.toml crates services infra/build)" ] ||
  die "the API's sources have uncommitted changes; commit them so the release matches $version" 2
release="s3://$artifacts/releases/api/$version"
# The binary is uploaded last, so its presence means the release is complete.
if as_account staging aws s3api head-object --bucket "$artifacts" --key "releases/api/$version/api" >/dev/null 2>&1; then
  log "api $version is already published"
else
  "$root/infra/host/build-release.sh" api
  # Signed as release.yml signs, with staging's KMS key and no transparency log, and verified as the hosts
  # verify before anything is uploaded; the SBOM is release.yml's.
  printf 'api %s %s\n' "$version" "$(cut -d' ' -f1 "$root/dist/api.sha256")" >"$root/dist/api.release"
  as_account staging cosign sign-blob --key awskms:///alias/sereno-release-signing \
    --signing-config "$root/scripts/deploy/signing-config.json" \
    --bundle "$root/dist/api.sigstore.json" "$root/dist/api.release" >/dev/null
  as_account staging aws ssm get-parameter --name /sereno/staging/release-signing/public-key \
    --query Parameter.Value --output text >"$work/release-signing.pem"
  "$root/scripts/deploy/verify-artifact.sh" api "$version" "$root/dist" "$work/release-signing.pem" ||
    die "the signed release does not verify against staging's release public key" 1
  for file in api.sha256 api.release api.sigstore.json api; do
    as_account staging aws s3 cp "$root/dist/$file" "$release/$file" --only-show-errors
  done
  log "published api $version"
fi
sha256="$(as_account staging aws s3 cp "$release/api.sha256" - | cut -d' ' -f1)"
[[ "$sha256" =~ ^[0-9a-f]{64}$ ]] || die "$release/api.sha256 holds no SHA-256" 2

# A backup from an earlier session means this host must restore its certificates, not obtain new ones.
saved="$(as_account staging aws s3api list-objects-v2 --bucket "$artifacts" --prefix caddy/certificates/ \
  --max-keys 1 --query KeyCount --output text)"
if [ "$saved" -gt 0 ]; then certificates_saved=true; else certificates_saved=false; fi

{
  echo "bucket = \"$state_bucket\""
  if [ "$local_run" = true ]; then
    printf 'assume_role = {\n  role_arn = "%s"\n}\n' "$TF_VAR_assume_role_arn"
  fi
} >"$work/backend.tfbackend"

# Up: the session opens before the apply, as in staging.yml, so its hours count from the first resource.
expires="$(as_account staging "$scripts/staging-ledger.sh" open "$state_bucket" "$hours")"
session_open=true
up_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
log "session open until $expires"
tf init -reconfigure -backend-config="$work/backend.tfbackend" -no-color >/dev/null
started=$SECONDS
tf apply -auto-approve -lock-timeout=30m -no-color
apply_seconds=$((SECONDS - started))
if [ "$apply_seconds" -lt 900 ]; then pass "apply from nothing in ${apply_seconds}s (< 15 min)"; else fail "apply took ${apply_seconds}s (>= 15 min)"; fi

host="$(tf output -raw host_instance_id)"
as_account staging aws ec2 create-tags --resources "$host" --tags "Key=sereno:expires-at,Value=$expires"
ip="$(as_account staging aws ec2 describe-instances --instance-ids "$host" \
  --query 'Reservations[0].Instances[0].PublicIpAddress' --output text)"
log "host $host at $ip"

# Creating the secret rotated it once (rotate_immediately); a manual rotation must work as well.
wait_rotation || die "the first rotation of sereno/staging/temporal/api-key did not finish"
version_id="$(as_account staging aws secretsmanager rotate-secret --secret-id sereno/staging/temporal/api-key \
  --query VersionId --output text)"
if wait_rotation "$version_id"; then pass "rotation of temporal/api-key finished ($version_id)"; else die "rotation $version_id did not finish"; fi

on_host 1200 "cloud-init status --wait >/dev/null || true; sereno-deploy api $version $sha256"

read -r -d '' host_checks <<'REMOTE' || true
token="$(curl -fsS -m 5 -X PUT -H 'X-aws-ec2-metadata-token-ttl-seconds: 60' http://169.254.169.254/latest/api/token)"
echo "public_ip=$(curl -fsS -m 5 -H "X-aws-ec2-metadata-token: $token" http://169.254.169.254/latest/meta-data/public-ipv4)"
echo "cloud_init=$(cloud-init status | sed -n 's/^status: //p')"
echo "cloud_init_errors=$(python3 -c 'import json; print(len(json.load(open("/run/cloud-init/result.json"))["v1"]["errors"]))')"
echo "system=$(systemctl is-system-running)"
echo "failed_units=$(systemctl --failed --no-legend --plain | awk '{print $1}' | paste -sd, -)"
# The API's address families leave out AF_NETLINK, which getaddrinfo uses for AI_ADDRCONFIG.
if systemd-run --quiet --wait --pipe --collect -p DynamicUser=yes \
  -p 'RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_VSOCK' getent ahosts saas-api.tmprl.cloud >/dev/null; then
  echo sandbox_dns=ok
else
  echo sandbox_dns=failed
fi
REMOTE
on_host 300 "$host_checks" | tee "$work/host-checks"
host_value() { sed -n "s/^$1=//p" "$work/host-checks"; }
if [ "$(host_value public_ip)" = "$ip" ]; then pass "the host booted on its Elastic IP $ip"; else fail "the host sees public IP $(host_value public_ip), not $ip"; fi
if [ "$(host_value cloud_init)" = "done" ] && [ "$(host_value cloud_init_errors)" = 0 ]; then pass "cloud-init done without errors"; else fail "cloud-init $(host_value cloud_init), $(host_value cloud_init_errors) errors"; fi
if [ "$(host_value system)" = running ] && [ -z "$(host_value failed_units)" ]; then pass "systemd running, no failed units"; else fail "systemd $(host_value system), failed units: $(host_value failed_units)"; fi
if [ "$(host_value sandbox_dns)" = ok ]; then pass "DNS resolves inside the API's address-family sandbox (no AF_NETLINK)"; else fail "DNS fails inside the API's sandbox"; fi

if body="$(curl -fsS --retry 20 --retry-all-errors --retry-delay 15 "https://$domain/healthz")" && [ "$body" = ok ]; then
  pass "https://$domain/healthz answers 200 ok"
else
  die "https://$domain/healthz does not answer"
fi
openssl s_client -connect "$ip:443" -servername "$domain" -verify_hostname "$domain" -verify_return_error \
  </dev/null >"$work/tls" 2>&1 || true
issuer="$(openssl x509 -noout -issuer <"$work/tls" 2>/dev/null || true)"
if grep -q 'Verify return code: 0 (ok)' "$work/tls" && grep -q 'TLSv1.3' "$work/tls" && [[ "$issuer" == *"Let's Encrypt"* ]]; then
  pass "TLS 1.3 with a valid Let's Encrypt certificate ($issuer)"
else
  fail "TLS: $(grep -E 'Verify return code|Protocol|New, ' "$work/tls" | paste -sd' ' -) $issuer"
fi
# Read again now that Caddy has served HTTPS: an issuance during the health check counts too.
obtained="$(on_host 120 "journalctl -b -u caddy --no-pager -o cat | grep -c 'certificate obtained successfully' || true")"
if [ "$certificates_saved" = true ]; then
  if [ "$obtained" = 0 ]; then pass "Caddy restored its certificates, none obtained"; else fail "Caddy obtained $obtained certificates despite the backup"; fi
else
  log "no certificates saved before this session; Caddy obtained $obtained"
fi
if on_host 300 sereno-tls-backup; then pass "certificates backed up to s3://$artifacts/caddy/"; else fail "certificate backup"; fi

for port in 80 22; do
  if port_closed "$ip" "$port"; then pass "port $port closed on $ip"; else fail "port $port answers on $ip"; fi
done
resolved="$(dig +short @1.1.1.1 "$domain" A)"
if [ "$resolved" = "$ip" ]; then pass "$domain resolves to $ip"; else fail "$domain resolves to [$resolved], not $ip"; fi
if [ -n "$(dig +short @1.1.1.1 sereno.finance DS)" ] && dig @1.1.1.1 +dnssec "$domain" A | grep -Eq '^;; flags:[a-z ]* ad[ ;]'; then
  pass "sereno.finance has a DS record and $domain validates (ad flag)"
else
  fail "DNSSEC: no DS or no ad flag for $domain"
fi

code=0
tf plan -detailed-exitcode -lock-timeout=30m -no-color >"$work/plan" 2>&1 || code=$?
if [ "$code" -eq 0 ]; then pass "plan -detailed-exitcode = 0 ($(grep -E '^No changes' "$work/plan"))"; else cat "$work/plan"; fail "plan -detailed-exitcode = $code"; fi

# A second rotation revokes the oldest key: exactly two stay active, and the API keeps running untouched.
before="$(api_unit)"
version_id="$(as_account staging aws secretsmanager rotate-secret --secret-id sereno/staging/temporal/api-key \
  --query VersionId --output text)"
wait_rotation "$version_id" || die "rotation $version_id did not finish"
current="$(stored_key_id AWSCURRENT)" previous="$(stored_key_id AWSPREVIOUS)"
deadline=$((SECONDS + 120))
while :; do
  api_keys >"$work/keys.json"
  active="$(jq -c '[.apiKeys[]? | select(.state == "RESOURCE_STATE_ACTIVE") | .id] | sort' "$work/keys.json")"
  [ "$(jq length <<<"$active")" -ne 2 ] && [ "$SECONDS" -lt "$deadline" ] || break
  sleep 10
done
jq -r '.apiKeys[]? | "temporal key \(.id) \(.spec.displayName) \(.state)"' "$work/keys.json"
if [ "$(jq length <<<"$active")" -eq 2 ] &&
  jq -e --arg c "$current" --arg p "$previous" 'index($c) != null and index($p) != null' <<<"$active" >/dev/null; then
  pass "exactly 2 active keys for $service_account: AWSCURRENT $current and AWSPREVIOUS $previous"
else
  fail "active keys $active; AWSCURRENT $current, AWSPREVIOUS $previous"
fi
after="$(api_unit)"
if [ "$before" = "$after" ] && [ "$(curl -fsS "https://$domain/healthz")" = ok ]; then
  pass "the API answers 200 after the rotation without a restart ($after)"
else
  fail "the API changed across the rotation: [$before] -> [$after]"
fi

if [ "$check_expiry" = true ]; then
  as_account staging aws ec2 create-tags --resources "$host" --tags "Key=sereno:expires-at,Value=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  started=$SECONDS
  while :; do
    state="$(as_account staging aws ec2 describe-instances --instance-ids "$host" \
      --query 'Reservations[0].Instances[0].State.Name' --output text)"
    [ "$state" != stopped ] && [ $((SECONDS - started)) -lt 900 ] || break
    sleep 20
  done
  if [ "$state" = stopped ]; then pass "the expiry timer powered the host off $((SECONDS - started))s after its expiry"; else fail "the host is $state 15 minutes after its expiry"; fi
fi

down
pass "destroy in ${destroy_seconds}s"
api_keys >"$work/keys.json"
live="$(jq -c '[.apiKeys[]? | select(.state | IN("RESOURCE_STATE_DELETING", "RESOURCE_STATE_DELETED") | not) | .id]' "$work/keys.json")"
if [ "$live" = "[]" ]; then pass "no API key of $service_account outlives the session"; else fail "keys of $service_account left after down: $live"; fi
if inventory; then pass "inventory empty after destroy"; else fail "inventory not empty after destroy"; fi

as_account staging "$scripts/staging-ledger.sh" show "$state_bucket" >"$work/ledger.jsonl"
month="$("$scripts/staging-hours.sh" "$work/ledger.jsonl" "$(date -u +%Y-%m)")"
echo
echo "staging session $up_at -> $down_at (apply ${apply_seconds}s, destroy ${destroy_seconds}s); $month of 40 hours used this month"
printf '%s\n' "${results[@]}"
[ "$failures" -eq 0 ]
